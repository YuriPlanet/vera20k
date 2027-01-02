//! FireAt6FF4CC/SpawnLaser6FD210 and support44ABD0 constructor comparisons.
//! Original Unit GetFLH and allocation failure are explicit native boundaries;
//! these tests do not claim Unit pose or allocator-failure parity.

use super::TargetKind;
use super::laser::{self, LaserBirth, LaserColor};
use crate::map::entities::EntityCategory;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::timer::CdTimer;
use crate::sim::world::{DelayedFire, PendingBuildingFire};
use crate::sim::world::{LifecycleOutput, Simulation, TickLane};
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn native() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_prism.json")
}

/// [`laser::laser_tracking_update`] over `sim`'s owners, as the client hands
/// them over.
fn tracking_update(
    sim: &Simulation,
    rules: &RuleSet,
    follow: &laser::LaserFollow,
) -> laser::LaserTrackingUpdate {
    laser::laser_tracking_update(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &sim.effective_shared_cell_dummy(),
        sim.session.binary_frame(),
        rules,
        follow,
    )
}

fn xyz(value: &Value) -> [i32; 3] {
    std::array::from_fn(|axis| value[axis].as_i64().unwrap() as i32)
}

fn coordinate(value: &Value) -> ProjectileCoord {
    let [x, y, z] = xyz(value);
    ProjectileCoord::new(x, y, z)
}

fn values_or(value: &Value, fallback: [i32; 3]) -> [i32; 3] {
    if value.is_array() {
        xyz(value)
    } else {
        fallback
    }
}

fn weapon_ini(name: &str, input: &Value) -> String {
    let is_laser = input["is_laser"].as_bool().unwrap_or(true);
    let house = input["house_color"].as_bool().unwrap_or(true);
    let single = input["single_color"].as_bool().unwrap_or(false);
    let big = input["big_laser"].as_bool().unwrap_or(false);
    let duration = input["duration_byte"].as_i64().unwrap_or(15);
    let [r, g, b] = values_or(&input["inner"], [100, 120, 140]);
    let [or, og, ob] = values_or(&input["outer"], [10, 20, 30]);
    let [sr, sg, sb] = values_or(&input["spread"], [0, 0, 0]);
    let thickness = input["laser_thickness"]
        .as_i64()
        .map_or_else(String::new, |value| format!("LaserThickness={value}\n"));
    let follow = input["laser_position_update"]
        .as_str()
        .map_or_else(String::new, |value| {
            format!("LaserPositionUpdate={value}\n")
        });
    let stop = input["laser_stop_on_firer_convert"]
        .as_bool()
        .map_or_else(String::new, |value| {
            format!(
                "LaserPositionUpdate.StopOnFirerConvert={}\n",
                if value { "yes" } else { "no" }
            )
        });
    let z_adjust = input["laser_z_adjust"]
        .as_i64()
        .map_or_else(String::new, |value| format!("LaserZAdjust={value}\n"));
    format!(
        "[{name}]\nIsLaser={is_laser}\nIsHouseColor={house}\nIsSingleColor={single}\nIsBigLaser={big}\n\
         LaserDuration={duration}\nLaserInnerColor={r},{g},{b}\n\
         LaserOuterColor={or},{og},{ob}\nLaserOuterSpread={sr},{sg},{sb}\n{thickness}{follow}{stop}{z_adjust}"
    )
}

fn fixture_rules(input: &Value) -> RuleSet {
    let support_duration = input["rules"]["duration"].as_i64().unwrap_or(15);
    let phobos = if input["phobos"].as_bool().unwrap_or(false) {
        "Phobos=yes\n"
    } else if input["phobos_off"].as_bool().unwrap_or(false) {
        "Phobos=no\n"
    } else {
        ""
    };
    let audio_z_adjust = input["global_laser_z_adjust"]
        .as_i64()
        .map_or_else(String::new, |value| {
            format!("[AudioVisual]\nLaserZAdjust={value}\n")
        });
    let selected = weapon_ini("LaserProbe", input);
    let (primary, current) = if input["current_weapon"].is_object() {
        (
            "CurrentProbe",
            weapon_ini("CurrentProbe", &input["current_weapon"]),
        )
    } else {
        ("LaserProbe", String::new())
    };
    let rules_ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nPrismType=ATESLA\nPrismSupportDuration={support_duration}\nPrismSupportDelay=45\n\
         {phobos}{audio_z_adjust}\
         [VehicleTypes]\n0=UNIT\n1=TARGET\n[InfantryTypes]\n0=INF\n\
         [BuildingTypes]\n0=ATESLA\n1=OTHER\n2=GAPOWR\n\
         [ATESLA]\nImage=GAPRIS\nStrength=600\nTurret=no\nPrimary={primary}\nSecondary=LaserProbe\n\
         [OTHER]\nImage=OTHERART\nStrength=600\nTurret=no\nPrimary={primary}\nSecondary=LaserProbe\n\
         [GAPOWR]\nStrength=750\n\
         [UNIT]\nImage=UNITART\nStrength=600\nPrimary=LaserProbe\n\
         [INF]\nStrength=125\nPrimary=LaserProbe\n\
         [TARGET]\nStrength=1000\n{selected}{current}"
    ));
    let [forward, lateral, height] = values_or(&input["unit_flh"], [0; 3]);
    let inf_art = if input["infantry_prone_flh"].as_bool().unwrap_or(false) {
        "[INF]\nPrimaryFireFLH=0,0,11\nPronePrimaryFireFLH=0,0,77\n".to_owned()
    } else if input["infantry_standing_burst_only"]
        .as_bool()
        .unwrap_or(false)
    {
        "[INF]\nPrimaryFireFLH=0,0,11\nPrimaryFireFLH.Burst0=0,0,55\n".to_owned()
    } else {
        String::new()
    };
    let art_ini = IniFile::from_str(&format!(
        "[GAPRIS]\nFoundation=1x1\nPrimaryFirePixelOffset=0,-4\n\
         PrimaryFireDualOffset=yes\nPrimaryFireFLH=0,0,378\n\
         [OTHERART]\nFoundation=1x1\nPrimaryFirePixelOffset=0,-4\n\
         [GAPOWR]\nFoundation=2x2\n[UNITART]\nPrimaryFireFLH={forward},{lateral},{height}\n\
         {inf_art}",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    rules
}

fn place(sim: &mut Simulation, id: u64, kind: &str, category: EntityCategory, at: [i32; 3]) {
    let mut entity = GameEntity::test_default(
        id,
        kind,
        "Americans",
        (at[0] / 256) as u16,
        (at[1] / 256) as u16,
    );
    entity.set_type_ref_for_test(sim.intern(kind));
    entity.set_owner_for_test(sim.intern("Americans"));
    entity.set_category_for_test(category);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(at[0] % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(at[1] % 256));
    entity.position.set_exact_z_leptons_for_test(Some(at[2]));
    entity
        .seldom
        .type_facts
        .set_foundation_for_test(if kind == "GAPOWR" { "2x2" } else { "1x1" }.into());
    sim.substrate.entities.insert(entity);
}

fn assert_birth(actual: LaserBirth, expected: &Value, name: &str, rules: &RuleSet) {
    assert_eq!(
        actual.frame,
        expected["timer_start"].as_i64().unwrap() as i32,
        "{name} frame"
    );
    assert_eq!(
        actual.from,
        coordinate(&expected["source"]),
        "{name} source"
    );
    assert_eq!(actual.to, coordinate(&expected["target"]), "{name} target");
    assert_eq!(
        actual.z_adjust,
        expected["z_adjust"].as_i64().unwrap() as i32,
        "{name} Z adjustment"
    );
    assert_eq!(
        actual.duration,
        expected["duration"].as_i64().unwrap() as i32,
        "{name} duration"
    );
    // The native widths are stock FireAt's; Ares Fire_IsLaser (100563D0)
    // replaces them ([`ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths`]).
    if !rules.ares() {
        assert_eq!(
            actual.width,
            expected["width"].as_i64().unwrap() as i32,
            "{name} width"
        );
        assert_eq!(
            actual.supported,
            expected["supported"] == 1,
            "{name} support flag"
        );
    }
}

#[test]
fn admitted_laser_births_match_original_building_and_unit_callers() {
    let corpus = native();
    let rows = corpus["laser_birth"].as_array().unwrap();
    assert_eq!(rows.len(), 29);
    let mut compared = 0;
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        if input["new_fails"] == true {
            // Rust Vec allocation is not a nullable native operator-new API.
            continue;
        }
        let rules = fixture_rules(input);
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        let unit = input["unit_boundary"].is_array();
        let source_kind = if unit {
            "UNIT"
        } else if input["non_prism"] == true {
            "OTHER"
        } else {
            "ATESLA"
        };
        // Native Unit rows explicitly supply this GetFLH boundary. A zero-FLH
        // stationary Rust Unit represents that same admitted coordinate.
        let source_at = if unit {
            xyz(&input["unit_boundary"])
        } else {
            values_or(&input["location"], [3200, 3200, 0])
        };
        place(
            &mut sim,
            1,
            source_kind,
            if unit {
                EntityCategory::Unit
            } else {
                EntityCategory::Structure
            },
            source_at,
        );
        let building_target = input["target_building"].is_object();
        let target_at = if building_target {
            xyz(&input["target_building"]["location"])
        } else {
            values_or(&input["target_location"], [640, 640, 0])
        };
        place(
            &mut sim,
            2,
            if building_target { "GAPOWR" } else { "TARGET" },
            if building_target {
                EntityCategory::Structure
            } else {
                EntityCategory::Unit
            },
            target_at,
        );
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        let count = input["master"]["count"].as_i64().unwrap_or(0) as i32;
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .building
            .prism_support_count
            .set_for_test(count);
        if input["kind"] == "support" {
            let to = if name == "production_support" {
                // Receiver FLH is independently established by the actual
                // native reader/GetFLH chain in this row and laser_flh.
                coordinate(&row["laser"]["target"])
            } else {
                let [x, y, z] = values_or(&input["payload"], [3600, 2700, 0]);
                ProjectileCoord::new(x, y, z)
            };
            laser::support(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.lifecycle_outputs,
                sim.map.resolved_terrain.as_ref(),
                &rules,
                1,
                to,
            );
        } else {
            laser::fired(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.lifecycle_outputs,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &rules,
                1,
                TargetKind::Entity(2),
                input["selected_slot"].as_i64().unwrap_or(0) as i32,
                rules.weapon("LaserProbe").unwrap(),
                count,
            );
        }
        let births = sim
            .lifecycle_outputs
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::LaserCreated(birth) => Some(*birth),
                _ => None,
            })
            .collect::<Vec<_>>();
        if row["laser"].is_null() {
            assert!(births.is_empty(), "{name}");
        } else {
            assert_eq!(births.len(), 1, "{name}");
            assert_birth(births[0], &row["laser"], name, &rules);
            if row["laser"]["house_color"] == 1 {
                assert_eq!(births[0].color, LaserColor::House(owner), "{name}");
            } else {
                let color = |key| xyz(&row["laser"][key]).map(|value| value as u8);
                assert_eq!(
                    births[0].color,
                    LaserColor::Explicit {
                        inner: color("inner"),
                        outer: color("outer"),
                        spread: color("spread"),
                    },
                    "{name}"
                );
            }
        }
        compared += 1;
    }
    assert_eq!(compared, 27);
}

/// FireAt `0x006FF549..0x006FF571`: an infantryman's (LUNR's) house-colour
/// laser is 2 wide like a Unit's; an explicit-colour one keeps 1.
#[test]
fn an_infantry_house_color_laser_is_two_wide() {
    for (house_color, width) in [(true, 2), (false, 1)] {
        let rules = fixture_rules(&json!({ "house_color": house_color }));
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        place(
            &mut sim,
            1,
            "INF",
            EntityCategory::Infantry,
            [3200, 3200, 0],
        );
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        laser::fired(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &rules,
            1,
            TargetKind::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            0,
        );
        let widths = sim
            .lifecycle_outputs
            .iter()
            .filter_map(|output| match output {
                LifecycleOutput::LaserCreated(birth) => Some(birth.width),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(widths, [width], "house colour {house_color}");
    }
}

/// Ares TechnoClass_Fire_IsLaser (100563D0, hook 0x6FF4DE) replaces FireAt's
/// widths: without `LaserThickness=` a non-building beam is 2 wide whatever
/// its colour and a non-Prism building's 3; a set thickness replaces both,
/// supported above 3 for a non-building. TechnoClass_FireLaser (100563A0,
/// hook 0x6FD438) gives a direct SpawnLaser a thickness above 1.
#[test]
fn ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let fire = |kind: &str, category, input: Value| {
        let rules = fixture_rules(&input);
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        place(&mut sim, 1, kind, category, [3200, 3200, 0]);
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        laser::fired(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &rules,
            1,
            TargetKind::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            0,
        );
        sim.lifecycle_outputs
            .iter()
            .find_map(|output| match output {
                LifecycleOutput::LaserCreated(birth) => Some((birth.width, birth.supported)),
                _ => None,
            })
    };
    let infantry = EntityCategory::Infantry;
    let building = EntityCategory::Structure;
    assert_eq!(
        fire("INF", infantry, json!({ "house_color": false })),
        Some((2, false))
    );
    assert_eq!(fire("OTHER", building, json!({})), Some((3, false)));
    assert_eq!(
        fire("INF", infantry, json!({ "laser_thickness": 5 })),
        Some((5, true))
    );
    assert_eq!(
        fire("OTHER", building, json!({ "laser_thickness": 5 })),
        Some((5, false))
    );

    let rules = fixture_rules(&json!({ "laser_thickness": 5 }));
    let mut sim = Simulation::new();
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [1280, 1280, 0]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [1536, 1280, 0]);
    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        Some(ProjectileCoord::new(1280, 1280, 0)),
    )
    .unwrap();
    assert_eq!((birth.width, birth.supported), (5, false));
}

#[test]
fn direct_laser_keeps_explicit_source_and_native_constructor_defaults() {
    let corpus = native();
    let row = corpus["laser_birth"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "production_main")
        .unwrap();
    let input = &row["input"];
    let rules = fixture_rules(input);
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    place(
        &mut sim,
        1,
        "ATESLA",
        EntityCategory::Structure,
        xyz(&input["location"]),
    );
    place(
        &mut sim,
        2,
        "GAPOWR",
        EntityCategory::Structure,
        xyz(&input["target_building"]["location"]),
    );
    let owner = sim.substrate.entities.get(1).unwrap().owner();
    let from = ProjectileCoord::new(9000, 12000, 1000);
    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        Some(from),
    )
    .unwrap();
    assert_eq!(birth.from, from);
    assert_eq!(birth.to, coordinate(&row["laser"]["target"]));
    // SpawnLaser6FD2C4 skips the building adjustment for an explicit source;
    // LaserDraw54FE60 defaults remain untouched without FireAt postprocessing.
    assert_eq!(birth.z_adjust, 0);
    assert_eq!((birth.width, birth.supported), (1, false));
    assert_eq!(
        birth.duration,
        row["laser"]["duration"].as_i64().unwrap() as i32
    );
    assert_eq!(birth.color, LaserColor::House(owner));

    for source in [None, Some(ProjectileCoord::new(0, 0, 0))] {
        let birth = *laser::create(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &rules,
            1,
            crate::sim::projectile::ProjectileTarget::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            source,
        )
        .unwrap();
        assert_eq!(birth.from, coordinate(&row["laser"]["source"]));
        assert_eq!(
            birth.z_adjust,
            row["laser"]["z_adjust"].as_i64().unwrap() as i32
        );
        assert_eq!((birth.width, birth.supported), (1, false));
    }
}

#[test]
fn phobos_laser_follow_local_flh_excludes_simple_but_source_uses_it() {
    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
        "infantry_prone_flh": true,
    }));
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
    let mut infantry = GameEntity::test_default_of_category(
        1,
        "INF",
        "Americans",
        12,
        12,
        EntityCategory::Infantry,
    );
    infantry.set_type_ref_for_test(sim.intern("INF"));
    infantry.set_owner_for_test(sim.intern("Americans"));
    infantry
        .infantry
        .as_mut()
        .expect("infantry state")
        .set_is_prone_for_test(true);
    sim.substrate.entities.insert(infantry);

    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap();
    let follow = birth.follow.expect("LaserPositionUpdate=all tracks firer");
    assert_eq!(
        follow.local_flh,
        crate::rules::flh::Flh::from([0, 0, 11]),
        "stored LaserRT local FLH consults GetBurstFLH then the weapon FLH, not GetSimpleFLH"
    );
    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(
        update.from,
        Some(birth.from),
        "the tracked source still calls GetFLH, whose Phobos hook falls back to the prone simple FLH"
    );
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .infantry
        .as_mut()
        .unwrap()
        .set_is_prone_for_test(false);
    let standing = tracking_update(&sim, &rules, &follow)
        .from
        .expect("the standing source is tracked");
    assert_eq!(
        standing.z,
        update.from.unwrap().z - 66,
        "the prone source height used PronePrimaryFireFLH=77 instead of the weapon FLH=11"
    );
}

#[test]
fn phobos_laser_follow_prone_without_posture_keys_source_skips_standing_burst_flh() {
    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
        "infantry_standing_burst_only": true,
    }));
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
    let mut infantry = GameEntity::test_default_of_category(
        1,
        "INF",
        "Americans",
        12,
        12,
        EntityCategory::Infantry,
    );
    infantry.set_type_ref_for_test(sim.intern("INF"));
    infantry.set_owner_for_test(sim.intern("Americans"));
    infantry
        .infantry
        .as_mut()
        .expect("infantry state")
        .set_is_prone_for_test(true);
    sim.substrate.entities.insert(infantry);

    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap();
    let follow = birth.follow.expect("LaserPositionUpdate=all tracks firer");
    assert_eq!(
        follow.local_flh,
        crate::rules::flh::Flh::from([0, 0, 11]),
        "prone infantry without posture keys skips the standing Burst.FLH table"
    );
    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(
        update.from,
        Some(birth.from),
        "the live tracked source also skips the standing Burst.FLH row and uses the weapon FLH"
    );
}

#[test]
fn phobos_laser_position_update_tracks_firer_and_target() {
    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
        "laser_stop_on_firer_convert": true,
    }));
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 0]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap();
    let follow = birth.follow.expect("LaserPositionUpdate=all tracks both");
    assert_eq!(follow.shooter, Some(1));
    assert_eq!(
        follow.target,
        Some(crate::sim::projectile::ProjectileTarget::Entity(2))
    );
    assert_eq!(follow.original_type, Some(sim.interner.intern("UNIT")));

    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(update.from, Some(birth.from));
    assert_eq!(update.to, Some(birth.to));

    // Moving the firer one cell moves the tracked muzzle by one cell; the
    // target coordinate is re-read independently.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .position
        .set_rx_for_test(13);
    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(
        update.from,
        Some(ProjectileCoord::new(
            birth.from.x + 256,
            birth.from.y,
            birth.from.z
        ))
    );
    assert_eq!(update.to, Some(birth.to));

    sim.substrate.entities.remove(2);
    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(
        update.from,
        Some(ProjectileCoord::new(
            birth.from.x + 256,
            birth.from.y,
            birth.from.z
        ))
    );
    assert_eq!(
        update.to, None,
        "a removed target keeps the last coordinate"
    );

    // `StopOnFirerConvert=yes` clears the firer endpoint when its type changes.
    let converted = sim.intern("TARGET");
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_type_ref_for_test(converted);
    let update = tracking_update(&sim, &rules, &follow);
    assert_eq!(update.from, None);
    assert!(
        update.clear_shooter,
        "the caller must clear the converted firer once"
    );

    // Phobos clears the pointer only while `OriginalType` is recorded; an
    // empty original type must leave the firer tracked.
    let mut without_original = follow;
    without_original.original_type = None;
    let update = tracking_update(&sim, &rules, &without_original);
    assert!(
        update.from.is_some(),
        "an absent OriginalType does not latch a conversion"
    );
    assert!(!update.clear_shooter);
}

fn tracked_unit_beam(sim: &mut Simulation, rules: &RuleSet) -> LaserBirth {
    *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap()
}

#[test]
fn phobos_tracking_preserves_the_birth_point_when_the_local_sum_wraps() {
    // The local height is exactly representable. Doubling it for tracking
    // and adding the unit's elevation crosses the signed coordinate limit.
    let height = 1_073_741_760;
    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
        "unit_flh": [0, 0, height],
    }));
    let mut sim = Simulation::new();
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 256]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
    let birth = tracked_unit_beam(&mut sim, &rules);
    let follow = birth.follow.unwrap();
    assert_eq!(follow.local_flh.height, height);
    assert_eq!(birth.from.z, height + 256);
    assert_eq!(
        tracking_update(&sim, &rules, &follow).from,
        Some(birth.from)
    );
}

#[test]
fn phobos_tracking_rotates_the_frozen_local_offset_after_a_shot() {
    use crate::rules::flh::Flh;
    use crate::sim::movement::FacingClass;

    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
        "unit_flh": [0, 32, 0],
    }));
    for burst in [0, 1] {
        let mut sim = Simulation::new();
        place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 0]);
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        if burst == 1 {
            sim.substrate
                .entities
                .get_mut(1)
                .unwrap()
                .seldom
                .weapon_burst
                .complete_shot(2);
        }
        let birth = tracked_unit_beam(&mut sim, &rules);
        let follow = birth.follow.unwrap();
        assert_eq!(follow.local_flh, Flh::from([0, 32, 0]));
        assert_eq!(follow.frozen_burst_index, burst);
        assert_eq!(
            tracking_update(&sim, &rules, &follow).from,
            Some(birth.from)
        );

        // The next shot changes parity. This beam retains its own index.
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .weapon_burst
            .complete_shot(2);
        *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = FacingClass::new(0x4000, 5);
        let after = tracking_update(&sim, &rules, &follow).from.unwrap();
        if burst == 1 {
            // The mirrored weapon and the unmirrored base cancel.
            assert_eq!(after, birth.from);
        } else {
            // Both offsets rotate together on the first shot.
            assert_eq!(after.x.abs_diff(birth.from.x), 64);
            assert_eq!(after.y.abs_diff(birth.from.y), 64);
        }
    }
}

#[test]
fn phobos_shrapnel_and_split_lasers_track_only_the_target() {
    let rules = fixture_rules(&json!({
        "phobos": true,
        "laser_position_update": "all",
    }));
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(200);
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 0]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
    let target = crate::sim::projectile::ProjectileTarget::Entity(2);
    let birth = *laser::create_with_options(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        target,
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
        true,
    )
    .unwrap();
    let follow = birth.follow.expect("shrapnel still tracks its target");
    assert_eq!(follow.shooter, None);
    assert_eq!(follow.target, Some(target));

    // SimulatedFiringLaser treats every split child as ignoreShooter.
    let owner = sim.intern("Americans");
    let output_start = sim.lifecycle_outputs.len();
    laser::create_effect(
        &sim.session,
        &mut sim.lifecycle_outputs,
        Some(owner),
        ProjectileCoord::new(1, 2, 3),
        ProjectileCoord::new(4, 5, 6),
        rules.weapon("LaserProbe").unwrap(),
        target,
        true,
    );
    let split = sim.lifecycle_outputs[output_start..]
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::LaserCreated(birth) => Some(*birth),
            _ => None,
        })
        .unwrap();
    let follow = split.follow.expect("split child tracks its target");
    assert_eq!(follow.shooter, None);
    assert_eq!(follow.target, Some(target));
}

#[test]
// The stock support beam; an Ares supporter without a support target does
// not beam (`techno_ai::ares_prism_forwarding`).
fn production_frame_orders_laser_update_before_delayed_support_birth() {
    let rules = fixture_rules(&json!({}));
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    let tower = sim
        .spawn_object("ATESLA", "Americans", 12, 12, 0, &rules)
        .unwrap();
    sim.resolve_type_handles(&rules);
    sim.session.set_binary_frame_for_test(200);
    let to = ProjectileCoord::new(3600, 2700, 0);
    let (source, mission) = sim.substrate.entities.get_mut_with_mission(tower).unwrap();
    source
        .building
        .pending_building_fire
        .set_for_test(Some(PendingBuildingFire::new(
            1,
            DelayedFire::SupportBeam { to },
        )));
    source.building.prism_support_count.set_for_test(2);
    source.mission_leaf.set_building_ready_latch(1);
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 200,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(200, 100),
    });
    sim.lifecycle_outputs.clear_for_test();
    let frame = sim
        .advance_app_frame(
            &[],
            &rules,
            67,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let relevant = frame
        .lifecycle_outputs
        .iter()
        .filter(|output| {
            matches!(
                output,
                LifecycleOutput::LaserUpdate { .. } | LifecycleOutput::LaserCreated(_)
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(relevant.len(), 2, "{relevant:?}");
    assert_eq!(*relevant[0], LifecycleOutput::LaserUpdate { frame: 200 });
    let LifecycleOutput::LaserCreated(birth) = relevant[1] else {
        panic!("support birth missing")
    };
    let corpus = native();
    let expected = corpus["laser_birth"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "support")
        .unwrap();
    assert_birth(
        *birth,
        &expected["laser"],
        "production support visit",
        &rules,
    );
    let source = sim.substrate.entities.get(tower).unwrap();
    assert!(source.building.pending_building_fire.pending().is_none());
    assert_eq!(source.building.prism_support_count.count(), 0);
    assert_eq!(
        sim.substrate.entities.rearm_timer(tower).unwrap().timer(),
        CdTimer::from_raw(
            expected["actor_after"]["rearm"][0].as_i64().unwrap() as i32,
            expected["actor_after"]["rearm"][1].as_i64().unwrap() as i32,
        )
    );
}

#[test]
fn phobos_single_color_laser_uses_single_color_variant_with_inner_rgb() {
    let rules = fixture_rules(&json!({
        "phobos": true,
        "house_color": false,
        "single_color": true,
        "inner": [240, 80, 40],
        "outer": [10, 20, 30],
    }));
    let mut sim = Simulation::new();
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [1280, 1280, 0]);
    place(&mut sim, 2, "TARGET", EntityCategory::Unit, [1536, 1280, 0]);
    let birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(birth.color, LaserColor::SingleColor([240, 80, 40]));

    // `create_effect` also routes IsSingleColor=yes to LaserColor::SingleColor.
    let output_start = sim.lifecycle_outputs.len();
    laser::create_effect(
        &sim.session,
        &mut sim.lifecycle_outputs,
        None,
        ProjectileCoord::new(1280, 1280, 0),
        ProjectileCoord::new(1536, 1280, 0),
        rules.weapon("LaserProbe").unwrap(),
        crate::sim::projectile::ProjectileTarget::Entity(2),
        true,
    );
    let effect = sim.lifecycle_outputs[output_start..]
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::LaserCreated(birth) => Some(*birth),
            _ => None,
        })
        .unwrap();
    assert_eq!(effect.color, LaserColor::SingleColor([240, 80, 40]));

    // IsHouseColor=yes keeps precedence over IsSingleColor=yes.
    let both_rules = fixture_rules(&json!({
        "phobos": true,
        "house_color": true,
        "single_color": true,
        "inner": [240, 80, 40],
    }));
    let owner = sim.intern("Americans");
    let house_birth = *laser::create(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.lifecycle_outputs,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &both_rules,
        1,
        crate::sim::projectile::ProjectileTarget::Entity(2),
        0,
        both_rules.weapon("LaserProbe").unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(house_birth.color, LaserColor::House(owner));
}

/// Phobos `LaserZAdjust=` (`Ext/WeaponType/Body.cpp:130`, hook `0x6FD3FD`,
/// `Misc/Hooks.LaserDraw.cpp:56-62`): the weapon's value, else
/// `[AudioVisual] LaserZAdjust`, adds to SpawnLaser's ZAdjust for an explicit
/// source too where the stock adjustment is 0; a weapon's own `0` overrides
/// the global. Stock (Phobos off, `[General] Phobos=no`) ignores both. The
/// value is depth only — large and negative values never move the endpoints
/// (the native overflow bug). Prism support beams keep ZAdjust 0.
#[test]
fn phobos_laser_z_adjust_offsets_depth_without_moving_the_endpoints() {
    let create = |input: Value, from: Option<ProjectileCoord>| {
        let rules = fixture_rules(&input);
        let mut sim = Simulation::new();
        sim.session.set_binary_frame_for_test(200);
        place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 0]);
        place(&mut sim, 2, "TARGET", EntityCategory::Unit, [640, 640, 0]);
        let birth = *laser::create(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.lifecycle_outputs,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &rules,
            1,
            crate::sim::projectile::ProjectileTarget::Entity(2),
            0,
            rules.weapon("LaserProbe").unwrap(),
            from,
        )
        .unwrap();
        (birth, rules, sim)
    };
    let from = ProjectileCoord::new(3000, 3000, 100);
    let (stock, ..) = create(json!({ "house_color": false }), Some(from));
    assert_eq!(stock.z_adjust, 0);
    let (stock_source, ..) = create(json!({ "house_color": false }), None);

    let (global, ..) = create(
        json!({ "house_color": false, "phobos": true, "global_laser_z_adjust": 30 }),
        Some(from),
    );
    assert_eq!(global.z_adjust, 30);
    let (weapon, ..) = create(
        json!({
            "house_color": false,
            "phobos": true,
            "global_laser_z_adjust": 30,
            "laser_z_adjust": 120,
        }),
        Some(from),
    );
    assert_eq!(weapon.z_adjust, 120);
    let (zero, ..) = create(
        json!({
            "house_color": false,
            "phobos": true,
            "global_laser_z_adjust": 30,
            "laser_z_adjust": 0,
        }),
        Some(from),
    );
    assert_eq!(zero.z_adjust, 0, "an authored zero overrides the global");

    let (computed, ..) = create(
        json!({ "house_color": false, "phobos": true, "laser_z_adjust": 120 }),
        None,
    );
    assert_eq!(computed.z_adjust, stock_source.z_adjust + 120);
    assert_eq!(
        (computed.from, computed.to),
        (stock_source.from, stock_source.to),
        "the Z adjustment never moves the endpoints"
    );

    let (off, ..) = create(
        json!({
            "house_color": false,
            "phobos_off": true,
            "global_laser_z_adjust": 30,
            "laser_z_adjust": 120,
        }),
        Some(from),
    );
    assert_eq!(off.z_adjust, 0, "[General] Phobos=no ignores both keys");

    let (large, ..) = create(
        json!({ "house_color": false, "phobos": true, "laser_z_adjust": 60000 }),
        Some(from),
    );
    assert_eq!(large.z_adjust, 60000);
    assert_eq!((large.from, large.to), (stock.from, stock.to));
    let (negative, ..) = create(
        json!({ "house_color": false, "phobos": true, "laser_z_adjust": -40 }),
        Some(from),
    );
    assert_eq!(negative.z_adjust, -40);
    assert_eq!((negative.from, negative.to), (stock.from, stock.to));

    // A Prism support beam is drawn by `BuildingClass` directly and never
    // passes SpawnLaser, so neither key touches it.
    let rules = fixture_rules(&json!({
        "house_color": false,
        "phobos": true,
        "global_laser_z_adjust": 30,
        "laser_z_adjust": 120,
    }));
    let mut sim = Simulation::new();
    place(&mut sim, 1, "UNIT", EntityCategory::Unit, [3200, 3200, 0]);
    let owner = sim.substrate.entities.get(1).unwrap().owner();
    laser::support_beam(
        &sim.session,
        &mut sim.lifecycle_outputs,
        &rules,
        owner,
        from,
        ProjectileCoord::new(640, 640, 0),
        Some(rules.weapon("LaserProbe").unwrap()),
        0,
        0,
    );
    let support = sim
        .lifecycle_outputs
        .iter()
        .find_map(|output| match output {
            LifecycleOutput::LaserCreated(birth) => Some(birth.z_adjust),
            _ => None,
        })
        .expect("support beam");
    assert_eq!(support, 0);
}
