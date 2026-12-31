//! Native comparisons for the curtain's tint on buildings, SHP vehicles and
//! voxel aircraft, from `tools/superweapon_oracle.py`'s sections
//! `drawshp_curtain_arm`, `draw_curtain_arm`, `building_anim_light`,
//! `building_colour_word`, `anim_colour_word`, `blit_pickers` and `blitters`.

use super::*;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL};
use crate::map::entities::EntityCategory;
use crate::map::lighting::CellLightGrid;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid, test_flat_cell};
use crate::render::palette_light::PaletteLight;
use crate::render::tactical_draw_plan::{BlitPolicy, SpriteEncoding};
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::scenario_session::ScenarioLightProfileUnits;
use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
use crate::sim::timer::CdTimer;
use serde_json::Value;

/// Retail RULESMD.INI's `[ColorAdd]`, as the oracle's Rules hold it.
#[cfg(not(feature = "phobos"))]
const RETAIL_COLOR_ADD: &str = "[ColorAdd]\nNone=0,0,0\nStrongRed=31,0,0\nStrongGreen=0,63,0\n\
    StrongBlue=0,0,31\nHighRed=24,0,0\nHighGreen=0,56,0\nHighBlue=0,0,24\n\
    BrightWhite=31,63,31\nLowWhite=7,7,7\nHighWhite=24,56,24\nMidWhite=14,28,14\n\
    Purple=15,0,15\nHighYellow=24,56,0\nTopYellow=16,32,0\n";
const TINT: [f32; 3] = [0.6, 0.9, 1.2];

fn oracle() -> &'static Value {
    crate::test_fixture::json("tools/superweapon_oracle.json")
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn timer(value: &Value) -> CdTimer {
    CdTimer::from_raw(int(&value[0]), int(&value[1]))
}

/// A Techno of the row's class under the row's curtain, at its tint stage,
/// with the curtain as the store-column value to install before capture.
fn curtained(row: &Value) -> (GameEntity, Option<InvulnerabilityState>) {
    let category = match row["kind"].as_str() {
        Some("unit") => EntityCategory::Unit,
        Some("aircraft") => EntityCategory::Aircraft,
        _ => EntityCategory::Structure,
    };
    let mut entity =
        GameEntity::test_default_of_category(1, "GAPOWR", "Americans", 10, 10, category);
    let invulnerability = Some(InvulnerabilityState::with_tint(
        timer(&row["curtain"]),
        InvulnKind::ForceShield,
        u8::try_from(int(&row["stage"])).unwrap(),
        timer(&row["tint"]),
    ));
    if !row["airstrike"].is_null() {
        entity.seldom.airstrike.set_test_link(Some(99));
    }
    (entity, invulnerability)
}

/// A building under the row's curtain: a Force Shield when IronCurtain wrote
/// its byte 1, else an Iron Curtain (`+0x1C4` holds 0 or 1; a 2 reads as not
/// shielded, as the Iron Curtain's 0 does).
#[cfg(not(feature = "phobos"))]
fn shielded(row: &Value) -> (GameEntity, Option<InvulnerabilityState>) {
    let mut entity = GameEntity::test_default_of_category(
        1,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let kind = if int(&row["shielded"]) == 1 {
        InvulnKind::ForceShield
    } else {
        InvulnKind::IronCurtain
    };
    let invulnerability = Some(InvulnerabilityState::new(timer(&row["curtain"]), kind));
    if !row["airstrike"].is_null() {
        entity.seldom.airstrike.set_test_link(Some(99));
    }
    (entity, invulnerability)
}

#[cfg(not(feature = "phobos"))]
fn rules(force_color: i32) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "{RETAIL_COLOR_ADD}[AudioVisual]\nForceShieldColor={force_color}\nLaserTargetColor=4\n"
    ));
    RuleSet::from_ini(&ini).unwrap()
}

/// The same for each `draw_curtain_arm` row (TechnoClass::Draw `0x00706776..
/// 0x007067E4`, the voxel draw's arm, run natively) for an aircraft and a
/// building: the intensity the voxel draw takes.
#[test]
fn the_voxel_draw_curtain_arm_matches_native() {
    assert_curtain_arm_matches("draw_curtain_arm");
}

/// Phobos TechnoClass_DrawVoxel_TintColor (0x706786) adds a shield's custom
/// intensity once before the curtain, including for building turret voxels.
/// SHP bodies keep their separate after-curtain hook (0x706389).
#[test]
fn building_voxel_shield_intensity_precedes_the_curtain_without_changing_shp() {
    let rows = oracle()["draw_curtain_arm"].as_array().unwrap();
    let row = |intensity| {
        rows.iter()
            .find(|row| {
                row["kind"] == "building"
                    && row["stage"] == 6
                    && row["intensity"] == intensity
                    && row["flash"] == 0
            })
            .unwrap()
    };
    let original = row(1000);
    let with_custom = row(1500);
    let custom = int(&with_custom["intensity"]) - int(&original["intensity"]);
    let (building_entity, building_invulnerability) = curtained(original);
    let building = ObjectRecord::of_test_with_invulnerability(&building_entity, building_invulnerability)
        .with_flashing_frames_for_test(int(&original["flash"]));
    let draw = |kind| {
        techno_effect_light_at(
            &building,
            TINT,
            PaletteLight::color_scheme([1000; 3], int(&original["intensity"])),
            int(&original["frame"]) as u32,
            false,
            custom,
            0,
            kind,
        )
        .1
        .brightness()
    };
    assert_eq!(draw(TechnoDraw::Voxel), int(&with_custom["out_intensity"]));
    assert_eq!(
        draw(TechnoDraw::Shape),
        int(&original["out_intensity"]) + custom
    );
}

fn assert_curtain_arm_matches(section: &str) {
    let oracle = oracle();
    let rows = oracle[section].as_array().unwrap();
    assert_eq!(rows.len(), 92);
    let mut sim = Simulation::new();
    let mut compared = 0;
    for row in rows {
        let intensity = int(&row["intensity"]);
        sim.session_mut_for_test()
            .set_binary_frame_for_test(int(&row["frame"]) as u32);
        let (curtained_entity, curtained_invulnerability) = curtained(row);
        let (tint, light) = techno_effect_light_at(
            &ObjectRecord::of_test_with_invulnerability(&curtained_entity, curtained_invulnerability)
                .with_flashing_frames_for_test(int(&row["flash"])),
            TINT,
            PaletteLight::color_scheme([1000; 3], intensity),
            sim.session().binary_frame(),
            row["airstrike"] == "self",
            0,
            0,
            if section == "draw_curtain_arm" {
                TechnoDraw::Voxel
            } else {
                TechnoDraw::Shape
            },
        );
        let out = int(&row["out_intensity"]);
        assert_eq!(light.brightness(), out, "{row}");
        assert_eq!(
            tint,
            TINT.map(|c| c * (out as f32 / intensity as f32)),
            "{row}"
        );
        compared += 1;
    }
    assert_eq!(compared, 92);
}

/// Each `building_colour_word` row (BuildingClass_DrawBody
/// `0x0043D386..0x0043D544` and BuildingClass::Draw `0x0043DC1C..0x0043DDF1`
/// run natively) in the active RGB565 format including airstrike markers: both blocks
/// give the same low 16 bits, which are [`shp_colour_word`]'s building arm.
/// Retail only: Phobos's `BuildingClass_Draw_TintColor` replaces the
/// airstrike part of this word.
#[cfg(not(feature = "phobos"))]
#[test]
fn the_building_colour_word_matches_native() {
    let oracle = oracle();
    let rows = oracle["building_colour_word"].as_array().unwrap();
    assert_eq!(rows.len(), 35);
    let mut sim = Simulation::new();
    let mut compared = 0;
    for row in rows {
        let native = row["draw_body_word"].as_u64().unwrap() & 0xFFFF;
        assert_eq!(native, row["draw_word"].as_u64().unwrap() & 0xFFFF, "{row}");
        if int(&row["pixel_format"]) != 2 {
            continue;
        }
        sim.session_mut_for_test()
            .set_binary_frame_for_test(int(&row["frame"]) as u32);
        let (shielded_entity, shielded_invulnerability) = shielded(row);
        let word = shp_colour_word(
            &ObjectRecord::of_test_with_invulnerability(&shielded_entity, shielded_invulnerability),
            &sim,
            &rules(int(&row["force_color"])),
            || row["shrouded"].as_bool().unwrap(),
        );
        assert_eq!(u64::from(word), native, "{row}");
        compared += 1;
    }
    assert_eq!(compared, 29);
}

/// Phobos `BuildingClass_Draw_TintColor` (`0x0043D386`) calls
/// `TechnoExt::GetTintColor(pThis, true, true, false)`: the active Force Shield
/// or Iron Curtain word (chosen by `ForceShielded`), then the strike owner's
/// word, then the custom tint. The stock building word has no Iron Curtain
/// part and keeps the native multi-format Force Shield conversion.
#[test]
fn phobos_building_colour_word_rebuilds_the_curtain_and_airstrike_parts() {
    fn rules(extra: &str) -> RuleSet {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[ColorAdd]\n0=0,0,0\n1=31,0,0\n2=0,0,31\n3=15,0,15\n\
             [AudioVisual]\nIronCurtainColor=1\nForceShieldColor=2\nLaserTargetColor=3\n{extra}"
        )))
        .unwrap();
        rules.set_phobos_for_test(true);
        rules
    }
    fn building(kind: InvulnKind, marked: bool) -> (GameEntity, Option<InvulnerabilityState>) {
        let mut entity = GameEntity::test_default_of_category(
            1,
            "GAPOWR",
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        );
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            kind,
        ));
        if marked {
            entity.seldom.airstrike.set_test_link(Some(99));
        }
        (entity, invulnerability)
    }
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let rules = rules("");
    let word = |kind, marked| {
        let (entity, invulnerability) = building(kind, marked);
        shp_colour_word(
            &ObjectRecord::of_test_in_with_invulnerability(&entity, None, &rules, invulnerability),
            &sim,
            &rules,
            || false,
        )
    };
    assert_eq!(
        word(InvulnKind::IronCurtain, false),
        rules.color_add.phobos_word(1, false)
    );
    assert_eq!(
        word(InvulnKind::ForceShield, false),
        rules.color_add.phobos_word(2, false)
    );
    assert_eq!(
        word(InvulnKind::IronCurtain, true),
        rules.color_add.phobos_word(1, false) | rules.color_add.phobos_word(3, false)
    );

    let mut stock = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\n1=31,0,0\n2=0,0,31\n[AudioVisual]\nIronCurtainColor=1\nForceShieldColor=2\n",
    ))
    .unwrap();
    stock.set_phobos_for_test(false);
    let (entity, curtain) = building(InvulnKind::IronCurtain, false);
    assert_eq!(
        shp_colour_word(
            &ObjectRecord::of_test_in_with_invulnerability(&entity, None, &stock, curtain),
            &sim,
            &stock,
            || false
        ),
        0,
        "stock keeps no Iron Curtain colour word"
    );
}

/// Phobos `TechnoClass_InvulnerabilityIntensity_Adjust` (`0x70E475`): the
/// extra tint is appended after the native clamp, scaled by 1000, and is
/// absent when the runtime switch is off.
#[test]
fn phobos_curtain_extra_tint_adds_the_documented_thousand_scale() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nIronCurtain.ExtraTintIntensity=0.4\nForceShield.ExtraTintIntensity=-0.25\n",
    ))
    .unwrap();
    assert_eq!(
        curtain_extra_tint(Some(&rules), Some(InvulnKind::IronCurtain)),
        400
    );
    assert_eq!(
        curtain_extra_tint(Some(&rules), Some(InvulnKind::ForceShield)),
        -250
    );
    rules.set_phobos_for_test(false);
    assert_eq!(
        curtain_extra_tint(Some(&rules), Some(InvulnKind::IronCurtain)),
        0,
        "the key is inert without the runtime switch"
    );
}

/// A spent curtain keeps its state until cleanup, but a unit/aircraft draw
/// does not read its phase during an airstrike. The building arm does, so
/// this test stays on the non-building path.
#[test]
fn phobos_curtain_extra_tint_does_not_leak_on_a_unit_airstrike() {
    let expired = InvulnerabilityState::with_tint(
        CdTimer::from_raw(1000, 0),
        InvulnKind::IronCurtain,
        10,
        CdTimer::default(),
    );
    let airstrike = crate::sim::superweapon::airstrike_tint::AirstrikeTintState::default();
    let light = |curtain: Option<&InvulnerabilityState>| {
        let state = TintLightState {
            building: false,
            custom_before_effects: false,
            flashed: false,
            curtain,
            curtain_extra: 400,
            airstrike: &airstrike,
            airstrike_active: true,
            frame: 1050,
            custom_intensity: 0,
        };
        effect_light([1.; 3], PaletteLight::color_scheme([1000; 3], 1000), state)
            .1
            .brightness()
    };
    assert_eq!(
        light(Some(&expired)),
        light(None),
        "the expired curtain must not add its extra to the airstrike"
    );
}

/// With `ColorAddUse8BitRGB=yes` Phobos runs `Drawing::RGB_To_Int`, so the
/// `[ColorAdd]` channels are 0..=255 and the RGB565 shifts downscale them.
#[test]
fn phobos_building_colour_word_reads_eight_bit_rgb_entries() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\n0=0,0,0\n1=248,4,8\n2=4,248,8\n\
         [AudioVisual]\nIronCurtainColor=1\nForceShieldColor=2\nColorAddUse8BitRGB=yes\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(true);
    assert!(rules.general.color_add_use_8bit_rgb);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    for (kind, index, expected) in [
        (InvulnKind::IronCurtain, 1, 0xF821),
        (InvulnKind::ForceShield, 2, 0x07C1),
    ] {
        let entity = GameEntity::test_default_of_category(
            1,
            "GAPOWR",
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        );
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            kind,
        ));
        assert_eq!(
            shp_colour_word(
                &ObjectRecord::of_test_in_with_invulnerability(&entity, None, &rules, invulnerability),
                &sim,
                &rules,
                || false,
            ),
            expected,
            "{kind:?}"
        );
        assert_eq!(rules.color_add.phobos_word(index, true), expected);
    }
}

/// Phobos `[AudioVisual] ColorAddUse8BitRGB=` is a Phobos reader's key: present
/// in a game's rules it turns the extension on, and an absent key keeps the
/// stock RGB565-magnitude path.
#[test]
fn phobos_building_colour_word_keeps_stock_for_an_absent_eight_bit_key() {
    let stock = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\n1=31,0,0\n[AudioVisual]\nIronCurtainColor=1\n",
    ))
    .unwrap();
    assert!(!stock.general.color_add_use_8bit_rgb);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let entity = GameEntity::test_default_of_category(
        1,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let invulnerability = Some(InvulnerabilityState::new(
        CdTimer::from_raw(1000, 100),
        InvulnKind::IronCurtain,
    ));
    assert_eq!(
        shp_colour_word(
            &ObjectRecord::of_test_with_invulnerability(&entity, invulnerability),
            &sim,
            &stock,
            || false
        ),
        0
    );
}

/// Phobos `InfantryClass_Draw_TintColor` (`0x518FC8`) and
/// `TechnoClass_DrawObject_TintColor` (`0x706389`) rebuild the non-building
/// word: the active Force Shield or Iron Curtain word, the strike owner's
/// word, then the berserk word for Infantry and SHP Units (not Aircraft).
#[test]
fn phobos_non_building_shp_colour_words_rebuild_the_curtain_and_berserk_parts() {
    let make_rules = |phobos: bool| {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[ColorAdd]\n0=0,0,0\n1=31,0,0\n2=0,0,31\n3=15,0,15\n4=0,15,0\n\
             [AudioVisual]\nIronCurtainColor=1\nForceShieldColor=2\nLaserTargetColor=3\n\
             BerserkColor=4\n",
        ))
        .unwrap();
        rules.set_phobos_for_test(phobos);
        rules
    };
    let rules = make_rules(true);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let word = |category, kind, berserk, shield, marked| {
        let mut entity =
            GameEntity::test_default_of_category(1, kind, "Americans", 10, 10, category);
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            shield,
        ));
        if marked {
            entity.seldom.airstrike.set_test_marker(Some(99));
        }
        shp_colour_word(
            &ObjectRecord::of_test_in_with_hot_and_berserk_and_invulnerability(
                &entity,
                crate::sim::movement::FacingClass::default(),
                crate::sim::entity_store::HotStatus::default(),
                None,
                &rules,
                berserk,
                invulnerability,
            ),
            &sim,
            &rules,
            || false,
        )
    };
    let ic = rules.color_add.phobos_word(1, false);
    let fs = rules.color_add.phobos_word(2, false);
    let laser = rules.color_add.phobos_word(3, false);
    let berserk = rules.color_add.phobos_word(4, false);

    assert_eq!(
        word(
            EntityCategory::Infantry,
            "E1",
            false,
            InvulnKind::IronCurtain,
            false
        ),
        ic
    );
    assert_eq!(
        word(
            EntityCategory::Infantry,
            "E1",
            true,
            InvulnKind::IronCurtain,
            false
        ),
        ic | berserk
    );
    assert_eq!(
        word(
            EntityCategory::Infantry,
            "E1",
            true,
            InvulnKind::ForceShield,
            false
        ),
        fs | berserk
    );
    assert_eq!(
        word(
            EntityCategory::Unit,
            "MTNK",
            true,
            InvulnKind::IronCurtain,
            false
        ),
        ic | berserk
    );
    assert_eq!(
        word(
            EntityCategory::Aircraft,
            "BPLN",
            true,
            InvulnKind::IronCurtain,
            false
        ),
        ic,
        "SHP Aircraft takes no berserk part"
    );
    assert_eq!(
        word(
            EntityCategory::Unit,
            "MTNK",
            true,
            InvulnKind::IronCurtain,
            true
        ),
        ic | laser | berserk
    );

    let stock = make_rules(false);
    let stock_word = |category, kind, shield| {
        let entity = GameEntity::test_default_of_category(1, kind, "Americans", 10, 10, category);
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            shield,
        ));
        shp_colour_word(
            &ObjectRecord::of_test_in_with_hot_and_berserk_and_invulnerability(
                &entity,
                crate::sim::movement::FacingClass::default(),
                crate::sim::entity_store::HotStatus::default(),
                None,
                &stock,
                true,
                invulnerability,
            ),
            &sim,
            &stock,
            || false,
        )
    };
    assert_eq!(
        stock_word(EntityCategory::Infantry, "E1", InvulnKind::IronCurtain),
        stock.color_add.rgb565_word(4),
        "stock Infantry keeps only its native berserk word"
    );
    assert_eq!(
        stock_word(EntityCategory::Unit, "MTNK", InvulnKind::IronCurtain),
        0,
        "stock SHP vehicles pass no word"
    );
    assert_eq!(
        stock_word(EntityCategory::Aircraft, "BPLN", InvulnKind::IronCurtain),
        0,
        "stock SHP aircraft pass no word"
    );

    let mut eight = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\n0=0,0,0\n1=248,4,8\n\
         [AudioVisual]\nIronCurtainColor=1\nColorAddUse8BitRGB=yes\n",
    ))
    .unwrap();
    eight.set_phobos_for_test(true);
    let entity = GameEntity::test_default_of_category(
        1,
        "E1",
        "Americans",
        10,
        10,
        EntityCategory::Infantry,
    );
    let invulnerability = Some(InvulnerabilityState::new(
        CdTimer::from_raw(1000, 100),
        InvulnKind::IronCurtain,
    ));
    assert_eq!(
        shp_colour_word(
            &ObjectRecord::of_test_in_with_invulnerability(&entity, None, &eight, invulnerability),
            &sim,
            &eight,
            || false,
        ),
        0xF821,
        "the eight-bit reader reaches the non-building word"
    );
}

/// Phobos `UnitClass_DrawAsVoxel_Tint` (`0x73BF95`) admits berserk, while
/// `TechnoClass_DrawVoxel_TintColor` (`0x706786`) gives an Aircraft the
/// curtain and airstrike words only. Stock Unit voxels keep the native
/// IronCurtainColor and berserk words.
#[test]
fn phobos_voxel_colour_words_rebuild_unit_and_aircraft_arms() {
    let make_rules = |phobos: bool| {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[ColorAdd]\n0=0,0,0\n1=31,0,0\n2=0,0,31\n3=15,0,15\n4=0,15,0\n\
             [AudioVisual]\nIronCurtainColor=1\nForceShieldColor=2\nLaserTargetColor=3\n\
             BerserkColor=4\n",
        ))
        .unwrap();
        rules.set_phobos_for_test(phobos);
        rules
    };
    let rules = make_rules(true);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let word = |category, kind, berserk, shield, marked| {
        let mut entity =
            GameEntity::test_default_of_category(1, kind, "Americans", 10, 10, category);
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            shield,
        ));
        if marked {
            entity.seldom.airstrike.set_test_marker(Some(99));
        }
        let (_, light) = unit_voxel_effect_light(
            &ObjectRecord::of_test_in_with_hot_and_berserk_and_invulnerability(
                &entity,
                crate::sim::movement::FacingClass::default(),
                crate::sim::entity_store::HotStatus::default(),
                None,
                &rules,
                berserk,
                invulnerability,
            ),
            [1.; 3],
            PaletteLight::color_scheme([1000; 3], 1000),
            Some(&rules),
            &sim,
            1050,
        );
        light.colour_word()
    };
    let ic = rules.color_add.phobos_word(1, false);
    let fs = rules.color_add.phobos_word(2, false);
    let laser = rules.color_add.phobos_word(3, false);
    let berserk = rules.color_add.phobos_word(4, false);

    assert_eq!(
        word(
            EntityCategory::Unit,
            "MTNK",
            true,
            InvulnKind::IronCurtain,
            false
        ),
        ic | berserk
    );
    assert_eq!(
        word(
            EntityCategory::Unit,
            "MTNK",
            true,
            InvulnKind::ForceShield,
            false
        ),
        fs | berserk
    );
    assert_eq!(
        word(
            EntityCategory::Aircraft,
            "BPLN",
            true,
            InvulnKind::IronCurtain,
            false
        ),
        ic,
        "voxel Aircraft takes no berserk part"
    );
    assert_eq!(
        word(
            EntityCategory::Aircraft,
            "BPLN",
            true,
            InvulnKind::ForceShield,
            false
        ),
        fs
    );
    assert_eq!(
        word(
            EntityCategory::Unit,
            "MTNK",
            true,
            InvulnKind::IronCurtain,
            true
        ),
        ic | laser | berserk
    );

    let stock = make_rules(false);
    let stock_word = |category, kind, shield| {
        let entity = GameEntity::test_default_of_category(1, kind, "Americans", 10, 10, category);
        let invulnerability = Some(InvulnerabilityState::new(
            CdTimer::from_raw(1000, 100),
            shield,
        ));
        let (_, light) = unit_voxel_effect_light(
            &ObjectRecord::of_test_in_with_hot_and_berserk_and_invulnerability(
                &entity,
                crate::sim::movement::FacingClass::default(),
                crate::sim::entity_store::HotStatus::default(),
                None,
                &stock,
                true,
                invulnerability,
            ),
            [1.; 3],
            PaletteLight::color_scheme([1000; 3], 1000),
            Some(&stock),
            &sim,
            1050,
        );
        light.colour_word()
    };
    assert_eq!(
        stock_word(EntityCategory::Unit, "MTNK", InvulnKind::IronCurtain),
        stock.color_add.rgb565_word(1) | stock.color_add.rgb565_word(4),
        "stock Unit voxels keep the native IronCurtainColor and berserk words"
    );
    assert_eq!(
        stock_word(EntityCategory::Aircraft, "BPLN", InvulnKind::IronCurtain),
        0,
        "stock voxel Aircraft pass no word"
    );
}

/// Phobos `GetTintColor` applies the strike owner's colour word to every
/// marked Techno. The non-building arm has no Techno+294 link, so the frame
/// reads its serialized `AirstrikeTargetingMe` marker instead.
#[test]
fn a_marked_non_building_target_gets_the_airstrike_colour_word() {
    use crate::rules::ini_parser::IniFile;

    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[ColorAdd]\n4=0,0,31\n[AudioVisual]\nLaserTargetColor=4\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(true);
    let mut sim = Simulation::new();
    let expected = rules.color_add.rgb565_word(4);
    for (id, category) in [
        (1, EntityCategory::Unit),
        (2, EntityCategory::Infantry),
        (3, EntityCategory::Aircraft),
    ] {
        let mut entity =
            GameEntity::test_default_of_category(id, "MTNK", "Americans", 10, 10, category);
        entity.seldom.airstrike.set_test_marker(Some(99));
        sim.entities_mut_for_test().insert(entity);
        let marked = ObjectRecord::of_test_sim(&sim, &rules, id);
        assert!(
            marked.place.airstrike_tint_active,
            "{category:?} carries the stored marker into the frame"
        );
        assert_eq!(
            shp_colour_word(&marked, &sim, &rules, || false),
            expected,
            "{category:?}"
        );
        let (_, light) = techno_effect_light(
            &marked,
            TINT,
            PaletteLight::color_scheme([1000; 3], 1000),
            &sim,
            None,
            TechnoDraw::Voxel,
        );
        assert_eq!(
            light.brightness(),
            1000,
            "{category:?} keeps the colour word but no building-only tint stage"
        );
        sim.entities_mut_for_test().remove(id);
    }
}

/// Original Infantry518F90 -> Foot41C090 -> Techno705E00 -> Shape4AED70,
/// with physical E1/GI, a selected DarkRed Convert and admitted flat cells.
/// These retained draw inputs do not replay the gas or Infantry AI lifecycle.
#[test]
fn infantry_shp_material_matches_original_gi_draws() {
    let native =
        crate::test_fixture::json("tools/procedural_drawing_oracle/infantry_berserk_body.json");
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &battle.rules;
    let shared = &native["shared"];
    assert_eq!(
        rules.general.berserk_color,
        int(&shared["native_rules"]["berserk_color"])
    );
    assert_eq!(
        rules.general.extra_infantry_light,
        int(&shared["native_rules"]["extra_infantry_light"])
    );
    let object = rules.object("E1").unwrap();
    assert_eq!(
        object.image,
        shared["native_type"]["image"].as_str().unwrap()
    );
    assert_eq!(object.strength, int(&shared["native_type"]["strength"]));
    let sim = Simulation::new();
    let grid = CellLightGrid::new();
    let rows = native["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let gi = GameEntity::test_default_of_category(
            1,
            "E1",
            "Computer1",
            10,
            20,
            EntityCategory::Infantry,
        );
        let berserk = row["input"]["berserk"].as_bool().unwrap();
        let gi = ObjectRecord::of_test_with_berserk(&gi, berserk);
        let light = body_palette_light(&grid, (10, 20), body_extra_light(&gi, rules, &sim, None));
        let (_, light) = techno_effect_light(&gi, [1.; 3], light, &sim, None, TechnoDraw::Shape);
        assert_eq!(
            light.brightness(),
            int(&row["body"]["intensity"]),
            "{}",
            row["name"]
        );
        let word = shp_colour_word(&gi, &sim, rules, || {
            row["input"]["shrouded"].as_bool().unwrap()
        });
        assert_eq!(
            u64::from(word),
            row["body"]["colour_word"].as_u64().unwrap(),
            "{}",
            row["name"]
        );
    }
}

/// A production ChaosAttack installs and refreshes the existing Infantry
/// Berserk owner. The draw word follows that owner through ordinary frames
/// after a Move ends exposure. Native evidence for the word is the GI corpus;
/// this arena is a Rust integration regression, not a native world replay.
#[test]
#[ignore = "slow; CI runs it"]
fn ordinary_stock_gas_refresh_and_expiry_reach_the_infantry_shp_material() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    use crate::sim::world::{FrameEffects, TickLane};

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut rules = battle.rules;
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    let native =
        crate::test_fixture::json("tools/procedural_drawing_oracle/infantry_berserk_body.json");
    let active_word = native["rows"][1]["body"]["colour_word"].as_u64().unwrap() as u16;
    let mut histories = Vec::new();
    for move_step in [40, 120] {
        let mut sim = Simulation::with_seed(31);
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        for (name, human) in [("YuriCountry", true), ("Russians", false)] {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, 0, None, human, 0, 10);
            house.set_current_iq_for_test(if human {
                0
            } else {
                rules.general.max_iq_levels
            });
            sim.houses_mut_for_test().register(house);
        }
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.resolve_rule_animation_lists(&rules);
        let drone = sim
            .spawn_object("CAOS", "YuriCountry", 10, 10, 0, &rules)
            .unwrap();
        let gi = sim
            .spawn_object("E1", "Russians", 12, 10, 0, &rules)
            .unwrap();
        let owner = sim.entities().get(drone).unwrap().owner();
        let enemy = sim.entities().get(gi).unwrap().owner();
        sim.fog_mut_for_test().mark_visible_for_owner(owner, 12, 10);
        sim.fog_mut_for_test().mark_visible_for_owner(enemy, 10, 10);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        sim.queue_command(CommandEnvelope::new(
            owner,
            1,
            Command::Attack {
                attacker_id: drone,
                target_id: gi,
            },
        ));
        let mut gas_shots = Vec::new();
        let mut transitions = Vec::new();
        let mut active = false;
        assert_eq!(
            shp_colour_word(
                PresentationFrame::of_test(&sim, &rules).object(gi).unwrap(),
                &sim,
                &rules,
                || false
            ),
            0
        );
        for step in 1..=800 {
            if step == move_step {
                sim.queue_command(CommandEnvelope::new(
                    owner,
                    step,
                    Command::Move {
                        entity_id: drone,
                        target_rx: 2,
                        target_ry: 2,
                    },
                ));
            }
            let commands = sim.take_due_commands();
            let output = sim
                .advance_app_frame(
                    &commands,
                    &rules,
                    33,
                    TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .expect("ordinary gas integration frame");
            assert!(output.tick.frame_committed);
            for shot in output
                .fire_events
                .iter()
                .filter(|shot| shot.attacker_id == drone)
            {
                assert_eq!(sim.interner().resolve(shot.weapon_id), "ChaosAttack");
                gas_shots.push(step);
            }
            let (_entity, core) = sim
                .entities()
                .get_with_core(gi)
                .expect("gas does not kill the GI");
            assert_eq!(
                core.health().current(),
                rules.object("E1").unwrap().strength
            );
            let now = sim.entities().berserk_is_active(gi);
            if now != active {
                transitions.push((step, now));
                active = now;
            }
            let presentation = PresentationFrame::of_test(&sim, &rules);
            assert_eq!(
                shp_colour_word(presentation.object(gi).unwrap(), &sim, &rules, || false),
                if now { active_word } else { 0 },
                "Move{move_step}, step{step}: retained state reaches the draw material",
            );
        }
        assert_eq!(
            transitions.len(),
            2,
            "Move{move_step}: {transitions:?}, shots{gas_shots:?}"
        );
        assert!(transitions[0].1 && !transitions[1].1);
        histories.push((gas_shots, transitions[1].0));
    }
    assert_eq!(histories[0].0.len(), 1, "single exposure: {histories:?}");
    assert!(histories[1].0.len() > 1, "refresh exposure: {histories:?}");
    assert!(
        histories[1].1 > histories[0].1,
        "refresh postpones clearing: {histories:?}"
    );
}

/// The blitter each draw's flags pick (`blit_pickers`: ConvertClass
/// `0x00490B90`, compressed frames `0x00490E50`) and whether its tinted copy
/// ORs the colour word into the pixels its plain copy draws (`blitters`,
/// each run natively) are what [`BlitPolicy::ors_colour_word`] answers for
/// VERA's policy of that draw: DrawBody's pieces (flags 0x6E00, `opaque`),
/// AnimClass::DrawIt and other DrawSHP callers (0x2800, 0x2E00, `z_read`),
/// and the voxel cache blit, which always picks a compressed-frame blitter.
/// A hole and a pixel behind the Z line stay untouched, and only the low 16
/// bits of the word reach a pixel; [`PaletteLight::rgb565`] ORs a light's
/// word the same way.
#[test]
fn the_blitters_or_the_colour_word_as_the_policy_answers() {
    let oracle = oracle();
    let mut ors = std::collections::BTreeMap::new();
    for row in oracle["blitters"].as_array().unwrap() {
        let word = (row["word"].as_u64().unwrap() & 0xFFFF) as u16;
        let pixels = |name: &str| -> Vec<u16> {
            row[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|pixel| pixel.as_u64().unwrap() as u16)
                .collect()
        };
        let (plain, tinted) = (pixels("plain"), pixels("tinted"));
        assert_eq!(
            plain.iter().filter(|&&pixel| pixel == 0xAAAA).count(),
            2,
            "{row}"
        );
        let ored = plain
            .iter()
            .zip(&tinted)
            .all(|(&p, &t)| t == if p == 0xAAAA { p } else { p | word });
        if word == 0 {
            assert_eq!(plain, tinted, "{row}");
            continue;
        }
        assert!(ored || plain == tinted, "{row}");
        let field = row["field"].as_u64().unwrap();
        assert_eq!(*ors.entry(field).or_insert(ored), ored, "{row}");
        let light = PaletteLight::color_scheme([1000; 3], 1000);
        for index in [0u8, 5, 200] {
            let pixel = light.rgb565([90, 170, 250], index, 64);
            let with_word = light
                .with_colour_word(word)
                .rgb565([90, 170, 250], index, 64);
            assert_eq!(with_word, if index == 0 { pixel } else { pixel | word });
        }
    }
    let policy = |flags: u64| match flags {
        0x6E00 => BlitPolicy::opaque(SpriteEncoding::Plain),
        0x2E00 | 0x2800 => BlitPolicy::z_read(SpriteEncoding::Plain),
        other => panic!("flags {other:#x}"),
    };
    for row in oracle["blit_pickers"].as_array().unwrap() {
        let flags = row[0].as_u64().unwrap();
        let (uncompressed, compressed) = (row[1].as_u64().unwrap(), row[2].as_u64().unwrap());
        assert_eq!(
            policy(flags).ors_colour_word(false),
            ors[&uncompressed],
            "{row}"
        );
        assert_eq!(
            policy(flags).ors_colour_word(true),
            ors[&compressed],
            "{row}"
        );
        if flags == 0x2800 {
            let voxel = BlitPolicy::z_read(SpriteEncoding::Voxel);
            assert_eq!(voxel.ors_colour_word(false), ors[&compressed], "{row}");
        }
    }
    assert_eq!(ors.len(), 4);
}

/// Retail `[AudioVisual] ForceShieldColor=6` reads through the production
/// rules reader, and its `[ColorAdd]` entry, HighBlue, gives the word the
/// oracle's DrawBody computes from retail's table (`building_colour_word`'s
/// first row: 0x0018 in the low 16 bits).
#[test]
fn retail_force_shield_colour_is_high_blue() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert_eq!(rules.general.force_shield_color, 6);
    assert_eq!(
        rules.color_add.entries()[6].name.as_deref(),
        Some("HighBlue")
    );
    let oracle = oracle();
    let native = oracle["building_colour_word"][0]["draw_body_word"]
        .as_u64()
        .unwrap();
    assert_eq!(
        u64::from(
            rules
                .color_add
                .rgb565_word(rules.general.force_shield_color)
        ),
        native & 0xFFFF
    );
    assert_eq!(native & 0xFFFF, 0x0018);
}

/// UpdateAnimation reads before Techno updates either tint. Crossing the
/// random stage-three boundary must retain that pre-update sample, including
/// through serialization, instead of resampling the new stage at an old frame.
#[test]
fn building_animation_retains_the_pre_techno_airstrike_sample() {
    use crate::sim::rng::SimRng;
    let mut building = GameEntity::test_default_of_category(
        1,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let mut rng = SimRng::new(7);
    let mut tint = crate::sim::superweapon::airstrike_tint::AirstrikeTintState::default();
    tint.start(1000, 100000);
    for frame in 1000..1010 {
        tint.update_tint(frame, true, &mut rng);
    }
    building
        .building_art
        .capture_tint_sample(1010, false, None, &tint, true);
    tint.update_tint(1010, true, &mut rng);
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1011);
    let input = PaletteLight::color_scheme([1000; 3], 500);
    let mut record = ObjectRecord::of_test(&building);
    record.details_mut_for_test().airstrike_tint = tint;
    let grid = CellLightGrid::new();
    let (_, retained) = building_anim_light(&record, TINT, input, &grid, &sim, None);
    let (_, body) =
        techno_effect_light_at(&record, TINT, input, 1010, true, 0, 0, TechnoDraw::Shape);
    assert_eq!(retained.brightness(), 1000);
    let native: Value =
        serde_json::from_str(crate::test_fixture::text("tools/airstrike_tint.json")).unwrap();
    let row = native["intensities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r[0] == 0 && r[2] == 3 && r[3] == 24)
        .unwrap();
    assert_eq!(body.brightness(), int(&row[4][5]));
    assert_ne!(retained.brightness(), body.brightness());
    let serialized = serde_json::to_value(&building.building_art).unwrap();
    building.building_art = serde_json::from_value(serialized).unwrap();
    assert_eq!(
        building_anim_light(
            &ObjectRecord::of_test(&building),
            TINT,
            input,
            &grid,
            &sim,
            None
        )
        .1
        .brightness(),
        retained.brightness()
    );
}

#[test]
fn building_slots_apply_retained_effects_to_the_full_lamp_light() {
    let mut building = GameEntity::test_default_of_category(
        1,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(20);
    let cell = (10, 10);
    let mut grid = lighting::build_cell_light_grid_from_heights(
        [(cell, 0)],
        &LightingConfig {
            ambient: 0.5,
            ground: 0.0,
            ..Default::default()
        },
    );
    let centre = 10 * 256 + 128;
    let lamp = lighting::point_light_from_object([centre; 2], 1024, 200, [0; 3]).unwrap();
    lighting::accumulate_point_lights(&mut grid, &[lamp]);
    let smooth = body_palette_light_with_smooth(&grid, cell, 0, Some(15));
    assert_eq!(smooth.brightness(), 500);
    let slot =
        |record: &ObjectRecord| building_anim_light(record, TINT, smooth, &grid, &sim, None).1;
    let mut record = ObjectRecord::of_test(&building);
    assert_eq!(slot(&record), smooth);
    record.flashed = true;
    assert_eq!(slot(&record), PaletteLight::color_scheme([1000; 3], 1200));

    // The saved airstrike phase doubles the whole 700, even though the
    // current building is no longer marked. No second lamp sample follows.
    let strike = crate::sim::superweapon::airstrike_tint::AirstrikeTintState::with_tint(
        2,
        CdTimer::from_raw(10, 4),
    );
    building
        .building_art
        .capture_tint_sample(10, false, None, &strike, true);
    assert_eq!(
        slot(&ObjectRecord::of_test(&building)),
        PaletteLight::color_scheme([1000; 3], 1400)
    );

    // An active curtain on the slot's frame has expired by the body draw.
    let shield = InvulnerabilityState::new(CdTimer::from_raw(10, 4), InvulnKind::ForceShield);
    building
        .building_art
        .capture_tint_sample(11, false, Some(&shield), &Default::default(), false);
    assert!(!slot(&ObjectRecord::of_test(&building)).is_smooth());
    building
        .building_art
        .capture_tint_sample(19, false, Some(&shield), &Default::default(), false);
    assert_eq!(slot(&ObjectRecord::of_test(&building)), smooth);
}

/// Phobos `AnimClass_Draw_TintColor` (`0x423420`) checks
/// `pUnit->DeployAnim == pThis`, not merely an Anim owned by a Unit, and lets
/// that branch take the Unit's curtain and Berserk words.
#[test]
fn phobos_only_the_units_deploy_anim_takes_its_tint_word() {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::util::fixed_math::SIM_ZERO;

    let art = IniFile::from_str("[DEPLOY]\nEnd=2\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(
            "[General]\n\
             [AudioVisual]\nIronCurtainColor=1\nBerserkColor=4\n\
             [ColorAdd]\n0=0,0,0\n1=31,0,0\n4=0,15,0\n\
             [Animations]\n0=DEPLOY\n",
        ),
        &art,
        &[],
    )
    .unwrap();
    let mut art_registry = ArtRegistry::from_ini(&art);
    art_registry.bind_anim_frame_count_for_test("DEPLOY", 2);
    rules.install_art_fixture(art_registry);
    rules.set_phobos_for_test(true);

    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    let unit_id = unit.stable_id();
    sim.entities_mut_for_test().insert(unit);
    sim.entities_mut_for_test().set_invulnerability_for_test(
        unit_id,
        Some(InvulnerabilityState::new(
            CdTimer::from_raw(1050, 1000),
            InvulnKind::IronCurtain,
        )),
    );
    sim.entities_mut_for_test().set_berserk_for_test(
        unit_id,
        crate::sim::combat::BerserkState::for_test(true, 0),
    );

    let type_id = sim.interner_mut_for_test().intern("DEPLOY");
    let descriptor = AnimClassSpawnDescriptor {
        owner: Some(1),
        ..AnimClassSpawnDescriptor::new(type_id, 10, 10, SIM_ZERO, SIM_ZERO, 0)
    };
    let anim = sim
        .spawn_anim_at_world(
            &rules,
            descriptor,
            AnimWorldCoord {
                x: 10 * 256,
                y: 10 * 256,
                z: 0,
            },
        )
        .unwrap();
    sim.entities_mut_for_test()
        .get_mut_for_test(1)
        .unwrap()
        .retain_deploy_anim_for_test(anim);
    let frame = PresentationFrame::of_test(&sim, &rules);
    let presentation = sim.presentation_copy(sim.session().current_house(), None);
    let object = presentation.anim(anim).unwrap();
    let unit_record = phobos_deploying_anim_unit(object, &frame, &rules)
        .expect("the retained DeployAnim is the Unit's");
    assert!(unit_record.has_deploy_anim());
    assert_eq!(
        shp_colour_word(unit_record, &presentation, &rules, || false),
        rules.color_add.phobos_word(1, false) | rules.color_add.phobos_word(4, false)
    );

    // An owned Anim that is not the Unit's DeployAnim does not enter the
    // branch even though its Display owner is the same Unit.
    let other = sim
        .spawn_anim_at_world(
            &rules,
            AnimClassSpawnDescriptor {
                owner: Some(1),
                ..AnimClassSpawnDescriptor::new(type_id, 10, 10, SIM_ZERO, SIM_ZERO, 0)
            },
            AnimWorldCoord {
                x: 10 * 256,
                y: 10 * 256,
                z: 0,
            },
        )
        .unwrap();
    // A non-Unit owner (such as Infantry) does not enter the vehicle
    // deployment branch even if it retains a deployment animation id.
    let infantry = GameEntity::test_default_of_category(
        2,
        "E1",
        "Americans",
        11,
        10,
        EntityCategory::Infantry,
    );
    sim.entities_mut_for_test().insert(infantry);
    let infantry_anim = sim
        .spawn_anim_at_world(
            &rules,
            AnimClassSpawnDescriptor {
                owner: Some(2),
                ..AnimClassSpawnDescriptor::new(type_id, 11, 10, SIM_ZERO, SIM_ZERO, 0)
            },
            AnimWorldCoord {
                x: 11 * 256,
                y: 10 * 256,
                z: 0,
            },
        )
        .unwrap();
    sim.entities_mut_for_test()
        .get_mut_for_test(2)
        .unwrap()
        .retain_deploy_anim_for_test(infantry_anim);

    let frame = PresentationFrame::of_test(&sim, &rules);
    let presentation = sim.presentation_copy(sim.session().current_house(), None);
    assert!(
        phobos_deploying_anim_unit(presentation.anim(other).unwrap(), &frame, &rules).is_none()
    );
    assert!(
        phobos_deploying_anim_unit(presentation.anim(infantry_anim).unwrap(), &frame, &rules)
            .is_none(),
        "only Units enter the Phobos deployment animation branch"
    );
    rules.set_phobos_for_test(false);
    assert!(
        phobos_deploying_anim_unit(presentation.anim(anim).unwrap(), &frame, &rules).is_none(),
        "stock does not enter the Phobos Unit deployment branch"
    );
}

/// The native shroud clear runs after every Phobos tint hook, so a shrouded
/// SHP draw drops the whole colour word, including a module's custom tint.
/// Before that fix the Unit/Aircraft branch returned `class | custom` and the
/// Structure branch returned `custom` even while shrouded.
#[test]
fn shrouded_shp_draw_drops_custom_tint() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).unwrap();
    let unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    let mut record = ObjectRecord::of_test(&unit);
    record.set_module_tint_for_test(Some(([255, 0, 0], 1.0)));
    let sim = Simulation::new();
    assert_ne!(
        shp_colour_word(&record, &sim, &rules, || false),
        0,
        "the fixture's module tint must reach the unshrouded word"
    );
    assert_eq!(
        shp_colour_word(&record, &sim, &rules, || true),
        0,
        "native clears the whole word after the Phobos hook"
    );

    let building = GameEntity::test_default_of_category(
        2,
        "GAPOWR",
        "Americans",
        10,
        10,
        EntityCategory::Structure,
    );
    let mut building_record = ObjectRecord::of_test(&building);
    building_record.set_module_tint_for_test(Some(([255, 0, 0], 1.0)));
    assert_ne!(
        shp_colour_word(&building_record, &sim, &rules, || false),
        0,
        "the Structure branch must also expose its custom tint before shroud"
    );
    assert_eq!(
        shp_colour_word(&building_record, &sim, &rules, || true),
        0,
        "the Structure branch drops the custom tint while shrouded"
    );
}

/// Ordinary Jumpjet and aircraft draws take the Phobos level-light hooks, not
/// only a deploying animation: Unit/Infantry use GetJumpjetIntensity with the
/// Jumpjet multiplier and bridge bonus, Aircraft uses GetLevelIntensity with
/// AircraftLevelLightMultiplier (default 1.0, not the stock /208 divisor).
///
/// These are Phobos-only paths: gamemd has no entry point that executes the
/// extension multipliers, so the expected words below are source-derived
/// regressions, not native goldens.
#[test]
fn ordinary_phobos_level_lights_reach_the_body_palette() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nJumpjetLevelLightMultiplier=50%\n\
         AircraftLevelLightMultiplier=50%\n",
    ))
    .unwrap();
    assert_eq!(
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n"))
            .unwrap()
            .general
            .aircraft_level_light_multiplier,
        1.0
    );

    let mut sim = Simulation::new();
    let mut profile = ScenarioLightProfileUnits::normal_default();
    profile.level_units = 10;
    sim.session_mut_for_test()
        .lighting_mut()
        .set_normal_for_test(profile);
    let mut lighting = CellLightGrid::new();
    lighting.insert_profiled_light((10, 10), [1.0, 1.0, 1.0], 0.8);

    let mut unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
    unit.position.put_location(DriveCoord {
        x: 10 * 256,
        y: 10 * 256,
        z: 800,
    });
    sim.entities_mut_for_test().insert(unit);
    let record = ObjectRecord::of_test_sim(&sim, &rules, 1);
    assert_eq!(
        body_palette_light(
            &lighting,
            (10, 10),
            body_extra_light(&record, &rules, &sim, None)
        )
        .brightness(),
        838,
        "Unit's ordinary Jumpjet draw uses 10 * 800/104 * .5 + cell 800"
    );

    let mut infantry = GameEntity::test_default_of_category(
        2,
        "E1",
        "Americans",
        10,
        10,
        EntityCategory::Infantry,
    );
    infantry.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
    infantry.position.put_location(DriveCoord {
        x: 10 * 256,
        y: 10 * 256,
        z: 800,
    });
    let infantry_record = ObjectRecord::of_test_in(&infantry, None, &rules);
    assert!(phobos_jumpjet_level_light(&infantry_record, &rules));
    assert_eq!(
        body_palette_light(
            &lighting,
            (10, 10),
            body_extra_light(&infantry_record, &rules, &sim, None)
        )
        .brightness(),
        838,
        "Infantry's ordinary Jumpjet draw uses GetLevelIntensity plus ExtraInfantryLight"
    );

    let mut aircraft = GameEntity::test_default_of_category(
        3,
        "ORCA",
        "Americans",
        10,
        10,
        EntityCategory::Aircraft,
    );
    aircraft.position.put_location(DriveCoord {
        x: 10 * 256,
        y: 10 * 256,
        z: 1600,
    });
    let aircraft_record = ObjectRecord::of_test_in(&aircraft, None, &rules);
    assert_eq!(
        body_palette_light(
            &lighting,
            (10, 10),
            body_extra_light(&aircraft_record, &rules, &sim, None)
        )
        .brightness(),
        876,
        "Aircraft uses 10 * 1600/104 * .5 + cell 800, not the stock /208 term"
    );
}

/// Phobos `GetDeployingAnimIntensity` (`Hooks.Tint.cpp` 47-65) applies
/// `GetJumpjetIntensity` only to a Jumpjet Locomotor: the level term uses the
/// active scenario profile and `JumpjetLevelLightMultiplier`, the cell term
/// uses `Intensity_Normal`, and `IsOnBridge` adds four levels to the cell and
/// subtracts four from the height. A non-Jumpjet deployment uses only the
/// Unit's cell.
#[test]
fn jumpjet_deploy_anim_intensity_uses_level_cell_and_bridge() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\nJumpjetLevelLightMultiplier=50%\n",
    ))
    .unwrap();
    // Phobos' Valueable<double> accepts the percentage form.
    assert_eq!(rules.general.jumpjet_level_light_multiplier, 0.5);

    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let mut profile = ScenarioLightProfileUnits::normal_default();
    profile.level_units = 10;
    sim.session_mut_for_test()
        .lighting_mut()
        .set_normal_for_test(profile);
    let mut unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
    unit.position.put_location(DriveCoord {
        x: 10 * 256,
        y: 10 * 256,
        z: 800,
    });
    sim.entities_mut_for_test().insert(unit);
    let record = ObjectRecord::of_test_sim(&sim, &rules, 1);
    assert_eq!(record.place.flight_height, 800);
    assert!(!record.flashed);
    assert!(!record.place.airstrike_tint_active);
    assert_eq!(
        sim.session()
            .lighting()
            .profile(sim.lighting_cell_profile())
            .level_units,
        10
    );
    let mut lighting = CellLightGrid::new();
    lighting.insert_profiled_light((10, 10), [1.0, 1.0, 1.0], 0.8);
    let base = PaletteLight::color_scheme([1000; 3], 1000);
    let (_, light) =
        unit_deploy_anim_effect_light(&record, TINT, base, &sim, &lighting, None, &rules);
    // 10 * (800 / 104) * .5 + cell 800, truncated to 38 + 800.
    assert_eq!(light.brightness(), 838);

    // A Jumpjet's level term keeps `GetMapCoords`' physical cell even when
    // its navigation cell differs.
    let mut jumpjet_navigation_record = ObjectRecord::of_test_sim(&sim, &rules, 1);
    jumpjet_navigation_record.radar.navigation_cell_words = Some((11, 10));
    let mut jumpjet_navigation_lighting = CellLightGrid::new();
    jumpjet_navigation_lighting.insert_profiled_light((10, 10), [1.0, 1.0, 1.0], 0.8);
    jumpjet_navigation_lighting.insert_profiled_light((11, 10), [1.0, 1.0, 1.0], 0.9);
    let (_, jumpjet_navigation_light) = unit_deploy_anim_effect_light(
        &jumpjet_navigation_record,
        TINT,
        base,
        &sim,
        &jumpjet_navigation_lighting,
        None,
        &rules,
    );
    assert_eq!(
        jumpjet_navigation_light.brightness(),
        838,
        "Jumpjet deployment uses GetMapCoords()'s physical cell"
    );

    // On a bridge, GetLevelIntensity removes four levels from the height and
    // adds four levels to the cell.
    let mut bridge_sim = Simulation::new();
    let mut bridge_profile = ScenarioLightProfileUnits::normal_default();
    bridge_profile.level_units = 8;
    bridge_sim
        .session_mut_for_test()
        .lighting_mut()
        .set_normal_for_test(bridge_profile);
    let mut cells: Vec<_> = (0..16)
        .flat_map(|y| (0..16).map(move |x| test_flat_cell(x, y)))
        .collect();
    let bridge_cell = 10usize * 16 + 10;
    cells[bridge_cell].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
    cells[bridge_cell - 1].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
    let terrain = ResolvedTerrainGrid::from_cells(16, 16, cells);
    let mut bridge_unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    bridge_unit.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Jumpjet));
    bridge_unit.position.put_location(DriveCoord {
        x: 10 * 256,
        y: 10 * 256,
        z: 1600,
    });
    let bridge_record = ObjectRecord::of_test_in(&bridge_unit, Some(&terrain), &rules);
    let bridge_cells = NativeCellQuery::canonical(&terrain);
    let (_, bridge_light) = unit_deploy_anim_effect_light(
        &bridge_record,
        TINT,
        base,
        &bridge_sim,
        &lighting,
        Some(&bridge_cells),
        &rules,
    );
    // 8 * (1600 / 104 - 4) * .5 + (800 + 4 * 8), truncated to 45 + 832.
    assert_eq!(bridge_light.brightness(), 877);
    assert_eq!(
        body_palette_light(
            &lighting,
            (10, 10),
            body_extra_light(&bridge_record, &rules, &bridge_sim, Some(&bridge_cells))
        )
        .brightness(),
        877,
        "the ordinary Unit draw takes the same bridge bonus"
    );

    // A Drive deployment takes no level term: its cell's top scalar is the
    // whole base.
    let mut drive =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    drive.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    let mut drive_sim = Simulation::new();
    drive_sim.entities_mut_for_test().insert(drive);
    let drive_record = ObjectRecord::of_test_sim(&drive_sim, &rules, 1);
    let mut drive_lighting = CellLightGrid::new();
    drive_lighting.insert_profiled_light((10, 10), [1.0, 1.0, 1.0], 0.7);
    let (_, drive_light) = unit_deploy_anim_effect_light(
        &drive_record,
        TINT,
        base,
        &drive_sim,
        &drive_lighting,
        None,
        &rules,
    );
    assert_eq!(drive_light.brightness(), 700);

    // The non-Jumpjet arm uses `GetCell()`'s navigation cell, not the
    // physical `GetCoords` cell. Keep the unit at (10,10) and move only its
    // captured navigation cell to (11,10).
    let mut navigation_record = ObjectRecord::of_test_sim(&drive_sim, &rules, 1);
    navigation_record.radar.navigation_cell_words = Some((11, 10));
    let mut navigation_lighting = CellLightGrid::new();
    navigation_lighting.insert_profiled_light((10, 10), [1.0, 1.0, 1.0], 0.7);
    navigation_lighting.insert_profiled_light((11, 10), [1.0, 1.0, 1.0], 0.9);
    let (_, navigation_light) = unit_deploy_anim_effect_light(
        &navigation_record,
        TINT,
        base,
        &drive_sim,
        &navigation_lighting,
        None,
        &rules,
    );
    assert_eq!(
        navigation_light.brightness(),
        900,
        "non-Jumpjet deployment uses GetCell()'s navigation cell"
    );
}

/// `IsOnBridge` is the hook's cell-flag test: either own `BridgeHead` or
/// `BridgeDir`, or a north `BridgeHead` admits the bridge, but an own
/// `BridgeHead` also requires the west neighbour's `BridgeHead`.
#[test]
fn jumpjet_bridge_test_matches_the_native_cell_flags() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).unwrap();
    let unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 4, 4, EntityCategory::Unit);
    let record = ObjectRecord::of_test_in(&unit, None, &rules);
    let bridge = |own: u32, north: u32, west: u32| {
        let mut cells: Vec<_> = (0..8)
            .flat_map(|y| (0..8).map(move |x| test_flat_cell(x, y)))
            .collect();
        let own_cell = 4usize * 8 + 4;
        cells[own_cell].bridge_facts.raw_flags = own;
        cells[own_cell - 8].bridge_facts.raw_flags = north;
        cells[own_cell - 1].bridge_facts.raw_flags = west;
        let terrain = ResolvedTerrainGrid::from_cells(8, 8, cells);
        let query = NativeCellQuery::canonical(&terrain);
        phobos_is_on_bridge(&record, None, &query)
    };

    assert!(!bridge(0, 0, 0));
    assert!(bridge(BRIDGE_FLAG_DIRECTION_ZERO, 0, 0));
    assert!(bridge(0, BRIDGE_FLAG_STRUCTURAL, 0));
    assert!(!bridge(BRIDGE_FLAG_STRUCTURAL, 0, 0));
    assert!(bridge(BRIDGE_FLAG_STRUCTURAL, 0, BRIDGE_FLAG_STRUCTURAL));
}

/// The disguise SHP path skips the curtain and airstrike intensity stages;
/// the native flash stage is not one of them.
#[test]
fn disguise_shp_light_skips_only_the_tint_stages() {
    let unit =
        GameEntity::test_default_of_category(1, "MTNK", "Americans", 10, 10, EntityCategory::Unit);
    let invulnerability = Some(InvulnerabilityState::with_tint(
        CdTimer::from_raw(1050, 1000),
        InvulnKind::IronCurtain,
        2,
        CdTimer::default(),
    ));
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_binary_frame_for_test(1050);
    let input = PaletteLight::color_scheme([1000; 3], 1000);
    let record = ObjectRecord::of_test_with_invulnerability(&unit, invulnerability);
    let (_, normal) = techno_effect_light(&record, TINT, input, &sim, None, TechnoDraw::Shape);
    let (_, disguise) = techno_effect_light_without_tint(&record, TINT, input, &sim);
    assert_ne!(normal.brightness(), 1000);
    assert_eq!(disguise.brightness(), 1000);
}
