//! Retained Country GUI and parent ordering against executed component controls.
use super::*;
use crate::rules::country_loading::AresCountryLoading;
use crate::util::save_codec;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/rules_oracle/ares_country_loading.json")
}

#[test]
fn ares_country_loading_production_passes_and_save_keep_gui_without_sim_hash_changes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let root = IniFile::from_str(
        "[Countries]\n0=PARENT\n1=CHILD\n[Colors]\nFirst=0,0,128\nSecond=120,255,255\n[PARENT]\nFile.LoadScreen=parent.shp\nLoadScreenText.Name=Name:Parent\n[CHILD]\nParentCountry=PARENT\nFile.LoadScreen=child.shp\nLoadScreenText.Name=Name:Child\n",
    );
    let map = IniFile::from_str(
        "[CHILD]\nFile.LoadScreen=ignored-map.shp\nLoadScreenText.Name=Ignored\nLoadScreenText.Color=Second\n",
    );
    let mut layers = RulesLayerStack::new(root.clone());
    layers.push(RulesLayerKind::Scenario, map);
    let processed = layers.process().unwrap();
    let state = processed.native_registry_state();
    let child = state.families[&RulesTypeFamily::Country][1]
        .country_veterancy
        .loading();
    assert_eq!(child.files().0, "parent.shp"); // First primary GUI precedes inheritance.
    assert_eq!(child.labels()[0], "Name:Parent");
    assert_eq!(child.color_index(), 2); // Map's common color read still applies.
    let before_hash = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        state.families[&RulesTypeFamily::Country][1]
            .country_veterancy
            .hash(&mut h);
        h.finish()
    };
    let bytes = save_codec::serialize(state).unwrap();
    let restored: NativeRulesRegistryState = save_codec::deserialize(&bytes).unwrap();
    let mut reader = RulesPassProcessor::with_registry_state(restored);
    reader.process_house_family(&root, true);
    let country = &reader.families[&RulesTypeFamily::Country][1].country_veterancy;
    assert_eq!(country.loading().files().0, "child.shp"); // Consumed parent flag survives save.
    assert_eq!(country.loading().labels()[0], "Name:Child");
    let mut h = std::collections::hash_map::DefaultHasher::new();
    country.hash(&mut h);
    assert_eq!(
        h.finish(),
        before_hash,
        "GUI changes cannot affect simulation CRC"
    );
}

#[test]
fn ares_country_loading_filename_format_matches_native_sprintf() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for control in corpus()["filename_formats"].as_array().unwrap() {
        let mut ini = IniFile::empty();
        let mut section = IniSection::new("CONTROL".into());
        section.set("File.LoadScreen", control["template"].as_str().unwrap());
        ini.replace_first_section(section);
        let mut loading = AresCountryLoading::for_country_id("CONTROL");
        loading.read_primary(ini.section("CONTROL").unwrap());
        assert_eq!(
            loading
                .background_file(control["width"] == "640")
                .as_deref(),
            control["output"].as_str()
        );
    }
}
