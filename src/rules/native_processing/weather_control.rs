//! Two damaged Weather Control animations are spelled with a dash in
//! the original animation lists. The matching art already defines their
//! frames and sounds. Append them after all authored choices so no map
//! or script animation index changes.

use super::{RulesLayerStack, RulesPassProcessor, RulesTypeFamily};
use crate::rules::ini_parser::IniFile;
use crate::rules::sound_ini::SoundRegistry;

impl RulesLayerStack {
    pub(super) fn register_damaged_weather_anims(
        &self,
        processor: &mut RulesPassProcessor,
        art: &IniFile,
        sounds: &SoundRegistry,
    ) {
        // A map module can change the building after the last map INI pass.
        let family = RulesTypeFamily::Building;
        let Some(index) = processor.find_existing(family, "GAWEAT") else {
            return;
        };
        let image = processor.families[&family][index].object_image.image();
        let root = &self.layers[0].ini;
        let list = root.section_or_empty("Animations");
        let building = art.section_or_empty("GAWETH");
        if list.read_name("780", 32) != Some("GAWETH_E")
            || list.read_name("783", 32) != Some("GAWETH_G")
            || list.read_name("841", 32) != Some("CAPARS12D")
            || list.read_name("844", 32) != Some("CACHIG04D")
            || !image.eq_ignore_ascii_case("GAWETH")
        {
            return;
        }

        let first = processor.family_len(RulesTypeFamily::Animation);
        for (number, key, name, image) in [
            ("842", "SuperAnimDamaged", "GAWETH_ED", "GAWETH_E"),
            ("843", "SuperAnimThreeDamaged", "GAWETH_GD", "GAWETH_G"),
        ] {
            if !list.is_present(number)
                && building.read_name(key, 16) == Some(name)
                && art.section_or_empty(name).read_name("Image", 25) == Some(image)
            {
                processor.find_or_construct(RulesTypeFamily::Animation, name);
            }
        }
        processor.process_anim_family_from(first, art, sounds);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::effect_asset_catalog::tolerant_anim_class_roots;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::ruleset::RuleSet;

    const RULES: &str = "[BuildingTypes]\n0=GAWEAT\n[GAWEAT]\nImage=GAWETH\nStrength=1000\n\
        [Animations]\n780=GAWETH_E\n783=GAWETH_G\n841=CAPARS12D\n\
        842-GAWETH_ED\n843-GAWETH_GD\n844=CACHIG04D\n";
    const ART: &str = "[GAWETH]\nSuperAnim=GAWETH_E\nSuperAnimDamaged=GAWETH_ED\n\
        SuperAnimThree=GAWETH_G\nSuperAnimThreeDamaged=GAWETH_GD\n\
        [GAWETH_ED]\nImage=GAWETH_E\n[GAWETH_GD]\nImage=GAWETH_G\nStartSound=WeatherControlReadyLoop\n";

    fn owner(root: &str) -> NativeRulesProcessOwner {
        let sounds = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=WeatherControlReadyLoop\n[WeatherControlReadyLoop]\nSounds=loop1\n",
        ));
        NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str(root),
            None,
            IniFile::from_str(ART),
            sounds.into(),
            Default::default(),
        )
        .unwrap()
    }

    fn load(owner: &mut NativeRulesProcessOwner, map: &str) -> RuleSet {
        let mut rules = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::from_str(map),
            )
            .unwrap()
            .rules;
        rules.install_art_data(ArtRegistry::from_ini(owner.fixed_art()));
        rules
    }

    #[test]
    fn damaged_weather_art_and_sound_follow_map_animations_and_preserve_old_saves() {
        crate::test_fixture::on_game_stack(|| {
            let mut owner = owner(RULES);
            let map = "[Animations]\n0=MAPANIM\n";
            owner.use_legacy_weather_control(true);
            let old = load(&mut owner, map);
            assert!(!old.has_anim_type("GAWETH_ED"));
            assert!(!old.has_anim_type("GAWETH_GD"));
            owner.use_legacy_weather_control(false);
            let saved = owner
                .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
                .unwrap();
            assert_eq!(
                saved.anim_type_art_read_states(),
                old.anim_type_art_read_states()
            );
            let fresh = load(&mut owner, map);
            let previous = old.anim_type_art_read_states();
            assert!(old.has_anim_type("MAPANIM"));
            assert_eq!(
                &fresh.anim_type_art_read_states()[..previous.len()],
                previous
            );
            let roots = tolerant_anim_class_roots(&fresh);
            for name in ["GAWETH_ED", "GAWETH_GD"] {
                assert!(roots.iter().any(|root| root == name));
            }
            assert_eq!(
                fresh
                    .art()
                    .anim_runtime_config("GAWETH_GD")
                    .unwrap()
                    .start_sound
                    .as_deref(),
                Some("WEATHERCONTROLREADYLOOP")
            );
            let saved = owner
                .project_saved_scenario_rules(owner.saved_scenario_rules().unwrap())
                .unwrap();
            assert_eq!(
                saved.anim_type_art_read_states(),
                fresh.anim_type_art_read_states()
            );
        });
    }

    #[test]
    fn damaged_weather_respects_a_map_module_replacing_the_building_image() {
        use crate::rules::native_processing::{ExtRulesHook, ExtRulesLayer};

        struct ReplaceImage;
        impl ExtRulesHook for ReplaceImage {
            fn runs_at(&self, layer: ExtRulesLayer) -> bool {
                layer == ExtRulesLayer::Map
            }

            fn on_rules(
                &mut self,
                _: ExtRulesLayer,
                _: &IniFile,
                _: &RuleSet,
            ) -> Result<Option<IniFile>, String> {
                Ok(Some(IniFile::from_str("[GAWEAT]\nImage=CUSTOM\n")))
            }
        }

        crate::test_fixture::on_game_stack(|| {
            let (loaded, _) = owner(RULES)
                .load_scenario_with_ext_rules(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                    None::<(&IniFile, fn(RuleSet))>,
                    &mut ReplaceImage,
                )
                .unwrap();
            assert!(!loaded.rules.has_anim_type("GAWETH_ED"));
            assert!(!loaded.rules.has_anim_type("GAWETH_GD"));
        });
    }

    #[test]
    fn damaged_weather_respects_authored_entries_and_replacement_buildings() {
        crate::test_fixture::on_game_stack(|| {
            let mut custom = owner(&RULES.replace("842-GAWETH_ED", "842=OTHER"));
            let rules = load(&mut custom, "[Animations]\n0=GAWETH_GD\n");
            assert!(rules.has_anim_type("OTHER"));
            assert!(!rules.has_anim_type("GAWETH_ED"));
            assert_eq!(
                rules
                    .anim_type_art_read_states()
                    .iter()
                    .filter(|(id, _)| id == "GAWETH_GD")
                    .count(),
                1
            );
            let rules = load(&mut owner(RULES), "[GAWEAT]\nImage=CUSTOM\n");
            assert!(!rules.has_anim_type("GAWETH_ED"));
            assert!(!rules.has_anim_type("GAWETH_GD"));
        });
    }
}
