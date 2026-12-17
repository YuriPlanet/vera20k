//! Kratos `BuildingRange.*` rule reader tests (`BuildingRangeData.h`).

use super::kratos_building_range::{
    BuildingRangeMode, KratosBuildingRangeData, KratosBuildingRangeGlobals,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;

fn parse(text: &str) -> IniFile {
    IniFile::from_str(text)
}

fn building_rules(audio_visual: &str, yard_extra: &str) -> RuleSet {
    let ini = parse(&format!(
        "[BuildingTypes]\n0=YARD\n[AudioVisual]\n{audio_visual}\n\
         [YARD]\nStrength=1000\nFoundation=2x2\n{yard_extra}\n"
    ));
    RuleSet::from_ini(&ini).expect("BuildingRange fixture rules should parse")
}

#[test]
fn defaults_match_kratos_building_range_data() {
    let globals = KratosBuildingRangeGlobals::default();
    let data = globals.global();
    assert_eq!(*data, KratosBuildingRangeData::default());
    assert_eq!(data.mode, BuildingRangeMode::None);
    assert_eq!(data.color, [252, 252, 252]);
    assert!(data.dashed);
    assert_eq!(data.shp, "placerange.shp");
    assert_eq!(data.zero_frame_index, 0);
    let ini = parse("[YARD]\nStrength=1000\n");
    assert_eq!(
        globals.read_type(ini.section("YARD").unwrap(), ObjectCategory::Building),
        KratosBuildingRangeData::default()
    );
}

#[test]
fn audio_visual_defaults_and_building_overrides_cascade() {
    let ini = parse(
        "[AudioVisual]\n\
         BuildingRange.Mode=LINE\n\
         BuildingRange.Color=10,20,30\n\
         BuildingRange.Dashed=no\n\
         BuildingRange.SHP=MyRange.SHP\n\
         BuildingRange.ZeroFrameIndex=7\n\
         [YARD]\n\
         BuildingRange.Mode=shp\n\
         BuildingRange.Color=1,2,3\n\
         BuildingRange.Dashed=yes\n\
         BuildingRange.ZeroFrameIndex=-5\n",
    );
    let globals = KratosBuildingRangeGlobals::from_ini(&ini);
    let global = globals.global();
    assert_eq!(global.mode, BuildingRangeMode::Line);
    assert_eq!(global.color, [10, 20, 30]);
    assert!(!global.dashed);
    assert_eq!(global.shp, "myrange.shp");
    assert_eq!(global.zero_frame_index, 7);

    let yard = globals.read_type(ini.section("YARD").unwrap(), ObjectCategory::Building);
    assert_eq!(yard.mode, BuildingRangeMode::Shp);
    assert_eq!(yard.color, [1, 2, 3]);
    assert!(yard.dashed);
    assert_eq!(
        yard.shp, "myrange.shp",
        "a type that omits SHP keeps the AudioVisual value"
    );
    assert_eq!(yard.zero_frame_index, -5);
    assert_eq!(yard.effective_shp_file(), Some("myrange.shp"));
}

#[test]
fn mode_first_letter_and_invalid_value_keep_previous() {
    let ini = parse(
        "[AudioVisual]\n\
         BuildingRange.Mode=CELL\n\
         [YARD]\n\
         BuildingRange.Mode=banana\n\
         [OTHER]\n\
         BuildingRange.Mode=none\n\
         [SHPYARD]\n\
         BuildingRange.Mode=shp\n",
    );
    let globals = KratosBuildingRangeGlobals::from_ini(&ini);
    assert_eq!(globals.global().mode, BuildingRangeMode::Cell);
    assert_eq!(
        globals
            .read_type(ini.section("YARD").unwrap(), ObjectCategory::Building)
            .mode,
        BuildingRangeMode::Cell,
        "Kratos TryParse failure keeps the AudioVisual value"
    );
    assert_eq!(
        globals
            .read_type(ini.section("OTHER").unwrap(), ObjectCategory::Building)
            .mode,
        BuildingRangeMode::Cell,
        "NONE is not a parsed spelling and keeps the previous value"
    );
    assert_eq!(
        globals
            .read_type(ini.section("SHPYARD").unwrap(), ObjectCategory::Building)
            .mode,
        BuildingRangeMode::Shp
    );
}

#[test]
fn none_shp_name_disables_shp_file() {
    let ini = parse(
        "[AudioVisual]\n\
         BuildingRange.Mode=SHP\n\
         [YARD]\n\
         BuildingRange.SHP=None\n",
    );
    let globals = KratosBuildingRangeGlobals::from_ini(&ini);
    let yard = globals.read_type(ini.section("YARD").unwrap(), ObjectCategory::Building);
    assert_eq!(yard.mode, BuildingRangeMode::Shp);
    assert_eq!(yard.effective_shp_file(), None);

    let empty = parse(
        "[AudioVisual]\n\
         BuildingRange.Mode=SHP\n\
         [YARD]\n\
         Strength=1000\n\
         BuildingRange.SHP=\n",
    );
    let globals = KratosBuildingRangeGlobals::from_ini(&empty);
    assert_eq!(
        globals.global().effective_shp_file(),
        Some("placerange.shp")
    );
    let yard = globals.read_type(empty.section("YARD").unwrap(), ObjectCategory::Building);
    assert_eq!(
        yard.effective_shp_file(),
        Some("placerange.shp"),
        "an empty SHP value is absent in Kratos' INI cache and keeps the default name"
    );
}

#[test]
fn non_building_sections_do_not_read_building_range_keys() {
    let ini = parse(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\n\
         Strength=300\n\
         BuildingRange.Mode=LINE\n\
         BuildingRange.Color=9,8,7\n",
    );
    let globals = KratosBuildingRangeGlobals::from_ini(&ini);
    let tank = globals.read_type(ini.section("TANK").unwrap(), ObjectCategory::Vehicle);
    assert_eq!(tank, KratosBuildingRangeData::default());
    let rules = RuleSet::from_ini(&ini).expect("vehicle fixture rules should parse");
    assert!(
        !rules.kratos(),
        "BuildingRange keys outside BuildingType sections do not select Kratos"
    );
    assert_eq!(
        rules.object("TANK").unwrap().kratos_building_range(),
        &KratosBuildingRangeData::default()
    );
}

#[test]
fn building_range_keys_select_kratos_in_auto_and_resolve_on_building() {
    let plain = RuleSet::from_ini(&parse("")).unwrap();
    assert!(!plain.kratos());
    let retail_like = building_rules("", "");
    assert!(
        !retail_like.kratos(),
        "absent BuildingRange keys in [AudioVisual] and a building section keep Kratos off"
    );

    let rules = building_rules(
        "BuildingRange.Color=40,50,60",
        "BuildingRange.Mode=line\nBuildingRange.Dashed=no",
    );
    assert!(
        rules.kratos(),
        "AudioVisual and building keys turn Kratos on"
    );
    let yard = rules.object("YARD").unwrap();
    let range = yard.kratos_building_range();
    assert_eq!(range.mode, BuildingRangeMode::Line);
    assert_eq!(range.color, [40, 50, 60]);
    assert!(!range.dashed);
    assert_eq!(range.shp, "placerange.shp");

    for (key, value) in [
        ("BuildingRange.Mode", "line"),
        ("BuildingRange.Color", "1,2,3"),
        ("BuildingRange.Dashed", "no"),
        ("BuildingRange.SHP", "foo.shp"),
        ("BuildingRange.ZeroFrameIndex", "2"),
    ] {
        let rules = building_rules("", &format!("{key}={value}"));
        assert!(rules.kratos(), "YARD {key}={value} turns Kratos on in Auto");
    }
    let global_only = building_rules("BuildingRange.Mode=cell", "");
    assert!(
        global_only.kratos(),
        "AudioVisual BuildingRange key turns Kratos on in Auto"
    );
}
