//! The app's map music action, driven through the audio runtime from a
//! trigger: the original read and queue (moved from `audio::theme`'s tests,
//! which cannot reach the app's runtime).

use crate::audio::theme::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::theme_ini::catalog_from_ini;
use serde_json::Value;

fn slots(value: &Value) -> ThemeSlots {
    ThemeSlots {
        active: value[0].as_i64().unwrap() as i32,
        retained: value[1].as_i64().unwrap() as i32,
        pending: value[2].as_i64().unwrap() as i32,
    }
}

#[test]
fn map_music_action_follows_native_read_and_queue() {
    use crate::app::audio_runtime::AppAudioRuntime;
    use crate::map::map_file::MapFile;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::trigger_runtime::{ThemeRequest, TriggerEffect};
    use crate::sim::world::{FrameEffects, Simulation};

    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_music_theme.json",
    ))
    .unwrap();
    for case in fixture["controls"].as_array().unwrap() {
        let input = &case["input"];
        let actions = input["actions"].as_array().unwrap();
        let payload = actions
            .iter()
            .map(|raw| raw.as_str().unwrap())
            .collect::<Vec<_>>()
            .join(",");
        let map = MapFile::from_bytes(
            format!(
                "[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
                 [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
                 [VariableNames]\n9=MusicReady,0\n\
                 [Triggers]\nMUSIC=Neutral,<none>,Music,0,1,1,1,0\n\
                 [Tags]\nTMUSIC=0,Music,MUSIC\n\
                 [Events]\nMUSIC=1,36,0,9\n\
                 [Actions]\nMUSIC={},{payload}\n",
                actions.len(),
            )
            .as_bytes(),
        )
        .unwrap();
        let mut theme = ThemeRuntime::with_entries(catalog_from_ini(&IniFile::from_str(
            fixture["theme_ini"].as_str().unwrap(),
        )));
        let mut sim = Simulation::with_seed(31);
        sim.initialize_trigger_definitions(
            &map,
            &TeamAiIniRegistry::default(),
            None,
            None,
            theme.catalog(),
        );
        sim.classify_map_triggers(crate::rules::ruleset::RuleSet::empty_for_test());
        sim.set_trigger_variable_for_test(false, 9, true);
        let effects = sim.advance_triggers(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            None,
            &mut FrameEffects::default(),
        );
        assert_eq!(effects.len(), actions.len(), "{case}");

        let prior = &fixture["default_prior"];
        theme.set_state_for_test(
            input["scores"].as_bool().unwrap_or(true),
            ThemeSlots {
                retained: input["retained"]
                    .as_i64()
                    .unwrap_or(prior["slots"][1].as_i64().unwrap())
                    as i32,
                ..slots(&prior["slots"])
            },
            input["volume"]
                .as_i64()
                .unwrap_or(prior["volume"].as_i64().unwrap()) as i32,
        );
        let gates = ThemeGates {
            launcher_audio_available: input["device"].as_bool().unwrap_or(true),
            startup_suppressed: input["suppressed"].as_bool().unwrap_or(false),
        };
        let mut audio = AppAudioRuntime::without_outputs_for_test(theme, gates);
        for (index, effect) in effects.iter().enumerate() {
            let TriggerEffect::MusicTheme { request } = effect else {
                panic!("unexpected effect {effect:?}");
            };
            let resolved = match request {
                ThemeRequest::Name(name) => audio.theme.from_name(name),
                ThemeRequest::Index(index) => *index,
            };
            assert_eq!(resolved, case["parsed"][index], "{case}");
            let wall_ms = input["wall_times"][index].as_u64().unwrap_or(100);
            if input["stream"].as_bool().unwrap_or(false) {
                // Original stream calls are transport observations. Exercise
                // the existing device-independent Theme owner with that prior;
                // the app cases below require no audio device or fake player.
                let output = audio
                    .theme
                    .queue_song(resolved, gates, MusicOutputState::Playing);
                assert!(output.start.is_none(), "Queue never starts a track inline");
            } else {
                audio.queue_theme(request, wall_ms);
            }
        }
        assert_eq!(audio.theme.slots(), slots(&case["slots"]), "{case}");
        assert_eq!(audio.theme.fading(), case["fading"], "{case}");
        assert!(case["rng_draws"].as_array().unwrap().is_empty());
        if input["settle_at_ms"].as_u64().is_some() {
            // Original SetTarget/Tick execute in this control. The
            // observation is deliberately after both ramps finish, so the
            // stream's own interp is at rest; it is not a gain golden.
            let (playing, output) = audio.theme.still_playing(MusicOutputState::Playing);
            assert_eq!(playing, case["settled"]["playing"], "{case}");
            assert_eq!(output.stop_output, case["settled"]["stopped"], "{case}");
        }
    }
}
