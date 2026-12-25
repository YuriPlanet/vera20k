//! A deterministic, command-free smoke check of a selected mod's map.
use super::{HeadlessScenario, SIM_TICK_MS, SelectedScenario, battle_session, load_selected};
use crate::assets::asset_manager::AssetManager;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::sim::trigger_runtime::TriggerEffect;
use crate::sim::world::{FrameEffects, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchMode};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use vera20k_map::skirmish_modes::{BATTLE_MODE_ID, MpModeClass, skirmish_modes_from_assets};

#[derive(Debug, serde::Serialize)]
pub struct ScenarioCheck {
    pub map: String,
    pub rules: String,
    pub ares: bool,
    pub phobos: bool,
    pub human_difficulty: Option<i32>,
    pub mode_override: Option<String>,
    pub houses: usize,
    pub theater: String,
    pub triggers: usize,
    pub requested_frames: u32,
    /// Committed frames. A terminal step can deliver effects without committing.
    pub frames: u64,
    pub steps: u32,
    pub outcome: Option<HouseOutcomeKind>,
    pub local_trigger_effects: usize,
    /// One-based step of the first occurrence of each localized message.
    pub first_messages: BTreeMap<String, u32>,
}

fn battle_launch(assets: &AssetManager, map: &str) -> Result<MatchLaunchDescriptor> {
    let modes = skirmish_modes_from_assets(assets)?;
    let battle = modes
        .iter()
        .filter(|mode| mode.class == MpModeClass::Battle)
        .min_by_key(|mode| mode.id != BATTLE_MODE_ID)
        .with_context(|| format!("no Battle mode in {}", assets.ini_roots().modes()))?;
    let mut session = battle_session(map, &[(LaunchCountry::Russia, AiDifficulty::Normal)]);
    session.mode = SkirmishLaunchMode::from_game_mode(battle);
    MatchLaunchDescriptor::from_resolved(session).map_err(anyhow::Error::msg)
}

/// A dropship loadout holds the world until its player continues. Nobody is
/// here to choose, so accept the picks the map gives and let the battle begin.
fn start_with_the_default_loadout(scene: &mut HeadlessScenario) -> Result<()> {
    // Longer than the longest start countdown (10 s) at any game speed.
    const LIMIT: u32 = 10 * 120;
    let mut frames = 0;
    while scene.sim().dropship_phase_pending_or_active() {
        ensure!(frames < LIMIT, "the dropship loadout never ended");
        let sim = scene.sim();
        let tick = sim.session().tick();
        let accept: Vec<_> = sim
            .dropship_players()
            .into_iter()
            .filter(|&house| !sim.session().dropship_loadouts().has_committed(house))
            .map(|house| {
                let continues = Command::DropshipLoadout {
                    picks: Vec::new(),
                    base: Vec::new(),
                };
                CommandEnvelope::new(house, tick, continues)
            })
            .collect();
        scene.runtime.advance_frame(
            &accept,
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )?;
        frames += 1;
    }
    Ok(())
}

/// Start a fresh mission at the given human difficulty, or Battle for `None`.
/// Use the same opened provider throughout selection, loading and reporting.
pub fn check_selected(
    assets: &mut AssetManager,
    map: &str,
    difficulty: Option<i32>,
    frames: NonZeroU32,
) -> Result<ScenarioCheck> {
    let retail = assets.ra2_dir().to_owned();
    let descriptor;
    let (scenario, mode_override) = match difficulty {
        Some(difficulty) => (SelectedScenario::Mission { difficulty }, None),
        None => {
            // Startup archives omit the map packs mounted by skirmish discovery.
            vera20k_map::map::scenario_sources::register_loose_yro_archives(&retail, assets)?;
            descriptor = battle_launch(assets, map)?;
            let name = descriptor.session().mode.override_file.clone();
            (SelectedScenario::Battle(&descriptor), Some(name))
        }
    };
    let mut scene =
        load_selected(&retail, map, 0x5eed, assets, scenario).map_err(anyhow::Error::msg)?;
    ensure!(
        scene.sim().session().active_player_view_house().is_some(),
        "no player house"
    );
    start_with_the_default_loadout(&mut scene)?;
    let start = scene.sim().session().tick();
    let mut local_trigger_effects = 0;
    let mut first_messages = BTreeMap::new();
    let mut steps = 0;
    while steps < frames.get() && scene.sim().session().outcome_request().is_none() {
        let output = scene.runtime.advance_frame(
            &[],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )?;
        steps += 1;
        ensure!(
            output.tick.frame_committed || scene.sim().session().outcome_request().is_some(),
            "scenario stalled at step {steps}"
        );
        local_trigger_effects += output.trigger_effects.len();
        for effect in output.trigger_effects {
            if let TriggerEffect::LocalizedMessage { csf_label } = effect {
                first_messages.entry(csf_label).or_insert(steps);
            }
        }
    }
    let rules = &scene.runtime.resources.rules;
    let session = scene.sim().session();
    Ok(ScenarioCheck {
        map: map.to_owned(),
        rules: assets.ini_roots().rules().to_owned(),
        ares: rules.ares(),
        phobos: rules.phobos(),
        human_difficulty: difficulty,
        mode_override,
        houses: scene.sim().houses().len(),
        theater: scene.map.header.theater.clone(),
        triggers: scene.map.triggers.len(),
        requested_frames: frames.get(),
        frames: session.tick() - start,
        steps,
        outcome: session.outcome_request(),
        local_trigger_effects,
        first_messages,
    })
}

#[cfg(all(test, tests_vera_ai))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::rules::retail_ini_fixture::retail_assets;
    use crate::test_fixture::{TestDirectory, on_game_stack};
    use crate::util::ares_launch::AresSetting;

    const MISSION: &[u8] = b"[Basic]\nNewINIFormat=4\nPlayer=Americans\n\
        [Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,4,28,22\n\
        [IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n\
        [Houses]\n0=Americans\n1=Russians\n\
        [Americans]\nCountry=Americans\n[Russians]\nCountry=Russians\n\
        [Triggers]\nWIN=Americans,<none>,Finish,0,0,1,0,0\n\
        [Tags]\nWIN_TAG=0,Finish,WIN\n[Events]\nWIN=1,13,0,0\n\
        [Actions]\nWIN=2,11,4,DESC:WIN,0,0,0,0,A,67,0,0,0,0,0,0,A\n";

    #[test]
    fn mission_uses_the_selected_mods_named_ini_even_for_a_loose_path() {
        on_game_stack(|| {
            let Some((root, _)) = retail_assets() else {
                return;
            };
            let dir = TestDirectory::new("check-mission-rules");
            dir.write("Check.map", MISSION);
            dir.write(
                "Check.ini",
                b"[GlobalControls]\nAllowBypassBuildLimit=no,yes,no\n",
            );
            let path = dir.path().join("Check.map");
            for map in ["Check.map", "./Check.map", path.to_str().unwrap()] {
                let mut assets = AssetManager::with_mod_and_ares(
                    &root,
                    Some(dir.path()),
                    MediaArchiveMode::STOCK_DIGITAL,
                    AresSetting::On,
                    &Default::default(),
                )
                .unwrap();
                let scene = load_selected(
                    &root,
                    map,
                    1,
                    &mut assets,
                    SelectedScenario::Mission { difficulty: 1 },
                )
                .unwrap();
                let rules = &scene.runtime.resources.rules;
                assert_eq!(
                    [0, 1, 2].map(|row| rules.ares_ai_bypasses_build_limit(row)),
                    [false, true, false],
                    "mission INI for {map}"
                );
            }
        });
    }

    #[test]
    fn report_keeps_the_final_message_and_stops_on_an_uncommitted_outcome() {
        on_game_stack(|| {
            let Some((root, _)) = retail_assets() else {
                return;
            };
            let dir = TestDirectory::new("check-mission-outcome");
            dir.write("Finish.map", MISSION);
            let loss = crate::util::ini_writer::set_ini_values(
                MISSION,
                "Actions",
                &[("WIN", "2,11,4,DESC:LOSS,0,0,0,0,A,68,0,0,0,0,0,0,A")],
            );
            dir.write("Loss.map", &loss);
            for (map, outcome, label) in [
                ("Finish.map", "Victory", "DESC:WIN"),
                ("Loss.map", "Defeat", "DESC:LOSS"),
            ] {
                let mut assets = AssetManager::with_mod(
                    &root,
                    Some(dir.path()),
                    MediaArchiveMode::STOCK_DIGITAL,
                )
                .unwrap();
                let report =
                    check_selected(&mut assets, map, Some(1), NonZeroU32::new(30).unwrap())
                        .unwrap();
                let json = serde_json::to_value(report).unwrap();
                assert_eq!(json["outcome"], outcome);
                assert_eq!(json["frames"], 0);
                assert_eq!(json["steps"], 1);
                assert_eq!(json["triggers"], 1);
                assert_eq!(json["first_messages"][label], 1);
                // The message and the input lock raised by the campaign result.
                assert_eq!(json["local_trigger_effects"], 2);
            }
        });
    }

    #[test]
    fn battle_uses_the_mods_mode_and_runs_to_the_frame_limit() {
        on_game_stack(|| {
            let Some((root, _)) = retail_assets() else {
                return;
            };
            let dir = TestDirectory::new("check-battle");
            dir.write(
                "MPModesMD.ini",
                b"[FreeForAll]\n1=GUI:Other,STT:Other,Other.ini,other,true\n\
                [Battle]\n12=GUI:Custom,STT:Custom,Custom.ini,custom,false\n",
            );
            dir.write(
                "Custom.ini",
                b"[MultiplayerDialogSettings]\nAlliesAllowed=no\n[E1]\nStrength=432\n",
            );
            let mut assets =
                AssetManager::with_mod(&root, Some(dir.path()), MediaArchiveMode::STOCK_DIGITAL)
                    .unwrap();
            let launch = battle_launch(&assets, "XMP03T4.MAP").unwrap();
            assert_eq!(launch.session().mode.id, 12);
            assert!(!launch.session().mode.allies_allowed);
            let scene = load_selected(
                &root,
                "XMP03T4.MAP",
                1,
                &mut assets,
                SelectedScenario::Battle(&launch),
            )
            .unwrap();
            assert_eq!(
                scene.runtime.resources.rules.object("E1").unwrap().strength,
                432
            );
            let report = check_selected(
                &mut assets,
                "XMP03T4.MAP",
                None,
                NonZeroU32::new(3).unwrap(),
            )
            .unwrap();
            assert_eq!(report.mode_override.as_deref(), Some("Custom.ini"));
            assert_eq!((report.steps, report.frames, report.outcome), (3, 3, None));
        });
    }

    #[test]
    fn battle_finds_a_map_by_name_inside_a_mod_pack() {
        on_game_stack(|| {
            let Some((root, _)) = retail_assets() else {
                return;
            };
            let dir = crate::assets::asset_manager::test_support::TestDirectory::new("check-pack");
            dir.write_mix(
                "CheckMaps.yro",
                "PackedCheck.MAP",
                b"[Basic]\nNewINIFormat=4\nMultiplayerOnly=1\nMaxPlayers=2\n\
                  [Map]\nTheater=TEMPERATE\nSize=0,0,32,32\nLocalSize=2,4,28,22\n\
                  [Waypoints]\n0=24022\n1=28042\n[IsoMapPack5]\n1=CAAEABUAAAAAEQAA\n",
            );
            let mut assets =
                AssetManager::with_mod(&root, Some(dir.path()), MediaArchiveMode::STOCK_DIGITAL)
                    .unwrap();
            assert!(assets.resolve_ref("PackedCheck.MAP").is_none());
            let report =
                check_selected(&mut assets, "PackedCheck.MAP", None, NonZeroU32::MIN).unwrap();
            assert_eq!(report.frames, 1);
            assert_eq!(report.mode_override.as_deref(), Some("MPBattleMD.ini"));
        });
    }

    #[test]
    fn a_mod_without_battle_does_not_get_stock_rules() {
        let dir = TestDirectory::new("check-no-battle");
        dir.write(
            "MPModesMD.ini",
            b"[FreeForAll]\n1=GUI:Other,STT:Other,Other.ini,other,true\n",
        );
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let error = battle_launch(&assets, "test.map").err().unwrap();
        assert!(error.to_string().contains("no Battle mode"));
    }
}
