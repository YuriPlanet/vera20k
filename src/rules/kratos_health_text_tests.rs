//! Kratos HealthText rule reader tests (`Ext/TechnoType/HealthTextData.h`).

use super::kratos_health_text::{
    HealthTextAlign, HealthTextBand, HealthTextClass, HealthTextData, HealthTextStyle,
    KratosHealthTextGlobals,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;

fn parse(text: &str) -> IniFile {
    IniFile::from_str(text)
}

#[test]
fn defaults_follow_category_and_colour_tables() {
    let globals = KratosHealthTextGlobals::default();
    let building = globals.for_class(HealthTextClass::Building);
    assert_eq!(
        building.state(HealthTextBand::Green).style,
        HealthTextStyle::Full
    );
    assert_eq!(building.state(HealthTextBand::Yellow).color, [252, 212, 0]);
    assert_eq!(building.state(HealthTextBand::Red).zero_frame_index, 30);
    assert_eq!(
        globals
            .for_class(HealthTextClass::Infantry)
            .state(HealthTextBand::Green)
            .style,
        HealthTextStyle::Short
    );
    assert_eq!(
        globals
            .for_class(HealthTextClass::Infantry)
            .state(HealthTextBand::Green)
            .hover_style,
        HealthTextStyle::Short
    );
    for class in HealthTextClass::ALL {
        let data = globals.for_class(class);
        assert!(!data.hidden);
        for band in HealthTextBand::ALL {
            let state = data.state(band);
            assert_eq!(state.offset, [0, 0]);
            assert_eq!(state.shadow_offset, [1, 1]);
            assert_eq!(state.shadow_color, [82, 85, 82]);
            assert_eq!(state.shp, "pipsnum.shp");
            assert_eq!(state.image_size, [5, 8]);
            assert!(!state.use_shp);
        }
    }
}

#[test]
fn global_and_per_type_settings_cascade_in_order() {
    let ini = parse(
        "[AudioVisual]\n\
         HealthText.Hidden=no\n\
         HealthText.Color=1,2,3\n\
         HealthText.Green.Color=4,5,6\n\
         HealthText.Unit.Green.Color=7,8,9\n\
         HealthText.Unit.ShowEnemy=yes\n\
         HealthText.Unit.Offset=10,20\n\
         HealthText.Unit.Green.Hidden=yes\n\
         [HT_UNIT]\n\
         HealthText.Offset=30,40\n\
         HealthText.ShowEnemy=no\n\
         HealthText.Green.HoverStyle=percent\n\
         HealthText.Red.Color=200,201,202\n",
    );
    let globals = KratosHealthTextGlobals::from_ini(&ini);
    let unit = globals.for_class(HealthTextClass::Unit);
    assert_eq!(unit.state(HealthTextBand::Yellow).color, [1, 2, 3]);
    let green = unit.state(HealthTextBand::Green);
    assert!(green.hidden);
    assert_eq!(green.color, [7, 8, 9]);
    assert_eq!(green.offset, [10, 20]);
    assert!(unit.state(HealthTextBand::Yellow).show_enemy);
    assert_eq!(unit.state(HealthTextBand::Yellow).offset, [10, 20]);
    // Building and other categories only got the generic colour.
    assert_eq!(
        globals
            .for_class(HealthTextClass::Infantry)
            .state(HealthTextBand::Green)
            .color,
        [4, 5, 6]
    );

    let section = ini.section("HT_UNIT").expect("unit section");
    let data: HealthTextData = globals.read_type(section, ObjectCategory::Vehicle);
    assert_eq!(data.state(HealthTextBand::Green).offset, [30, 40]);
    assert_eq!(
        data.state(HealthTextBand::Green).hover_style,
        HealthTextStyle::Percent
    );
    assert!(!data.state(HealthTextBand::Green).show_enemy);
    assert_eq!(data.state(HealthTextBand::Red).color, [200, 201, 202]);
    // The colour override is applied after the per-type generic key.
    assert!(data.state(HealthTextBand::Green).hidden);
}

#[test]
fn invalid_values_keep_previous_and_partial_pairs_zero_unread_slots() {
    let ini = parse(
        "[AudioVisual]\n\
         HealthText.Unit.Offset=12\n\
         HealthText.Unit.ShadowColor=9,8\n\
         HealthText.Unit.Align=right\n\
         HealthText.Unit.Style=percent\n\
         HealthText.Unit.UseSHP=yes\n\
         HealthText.Unit.SHP=PIPS2.SHP\n\
         HealthText.Unit.ImageSize=6,7\n\
         HealthText.Unit.ZeroFrameIndex=44\n",
    );
    let globals = KratosHealthTextGlobals::from_ini(&ini);
    let unit = globals.for_class(HealthTextClass::Unit);
    let state = unit.state(HealthTextBand::Green);
    assert_eq!(state.offset, [12, 0]);
    assert_eq!(state.shadow_color, [9, 8, 0]);
    assert_eq!(state.align, HealthTextAlign::Right);
    assert_eq!(state.style, HealthTextStyle::Percent);
    assert!(state.use_shp);
    assert_eq!(state.shp, "pips2.shp");
    assert_eq!(state.image_size, [6, 7]);
    assert_eq!(state.zero_frame_index, 44);
}

#[test]
fn health_bar_hide_sets_the_category_kill_switch() {
    let ini = parse(
        "[AudioVisual]\n\
         HealthText.Hidden=no\n\
         HealthBar.Hide=yes\n",
    );
    let globals = KratosHealthTextGlobals::from_ini(&ini);
    for class in HealthTextClass::ALL {
        let data = globals.for_class(class);
        assert!(data.hidden);
        // Phobos' HealthBar.Hide only writes the category-level Hidden; the
        // per-band entities stay visible (HealthTextData::Read).
        assert!(!data.state(HealthTextBand::Green).hidden);
    }
    assert!(!HealthTextData::default_for(HealthTextClass::Unit).hidden);

    let ini = parse(
        "[AudioVisual]\n\
         HealthText.Unit.Hidden=yes\n\
         [HT_UNIT]\n\
         HealthBar.Hide=no\n",
    );
    let globals = KratosHealthTextGlobals::from_ini(&ini);
    let section = ini.section("HT_UNIT").expect("unit section");
    let data = globals.read_type(section, ObjectCategory::Vehicle);
    assert!(!data.hidden);
    assert!(data.state(HealthTextBand::Green).hidden);
}

#[test]
fn zero_frame_index_uses_ares_integer_semantics() {
    let ini = parse(
        "[HT_UNIT]\n\
         HealthText.Yellow.ZeroFrameIndex=10h\n\
         HealthText.Red.ZeroFrameIndex=abc\n",
    );
    let globals = KratosHealthTextGlobals::default();
    let section = ini.section("HT_UNIT").expect("unit section");
    let data = globals.read_type(section, ObjectCategory::Vehicle);
    assert_eq!(data.state(HealthTextBand::Yellow).zero_frame_index, 16);
    // A failed conversion keeps the inherited band default (30), not 0.
    assert_eq!(data.state(HealthTextBand::Red).zero_frame_index, 30);
}

#[test]
fn print_offset_matches_the_source_key_and_offset_remains_an_alias() {
    let ini = parse(
        "[HT_UNIT]\n\
         HealthText.PrintOffset=4,6\n\
         HealthText.Red.Offset=7,8\n",
    );
    let globals = KratosHealthTextGlobals::default();
    let section = ini.section("HT_UNIT").expect("unit section");
    let data = globals.read_type(section, ObjectCategory::Vehicle);
    assert_eq!(data.state(HealthTextBand::Green).offset, [4, 6]);
    assert_eq!(data.state(HealthTextBand::Red).offset, [7, 8]);
}
