//! Campaign victory plan and MapSelect resolution data/helpers.
//!
//! Plain-data plan and INI selection logic for campaign mission victories so
//! shell dialogs and message boxes can carry a `CampaignVictory` without
//! depending on `Layer::Entry`.

use std::collections::VecDeque;

use crate::app::match_bootstrap::PreparedCampaignStartup;
use crate::rules::ini_parser::IniFile;

/// INI read buffer capacity for MapSelect values.
const MAP_SELECT_VALUE_CAPACITY: usize = 0x400;

/// Resolves the `[Basic] Win=` movie for a campaign victory exit destination.
pub(crate) fn win_movie<'a>(
    destination: &crate::app::match_runtime::scenario_exit::ScenarioExitDestination,
    basic: &crate::map::basic::BasicSection,
    movies: &'a crate::rules::movies::MovieRegistry,
) -> Option<&'a str> {
    use crate::app::match_runtime::scenario_exit::ScenarioExitDestination;
    if !matches!(
        destination,
        ScenarioExitDestination::CampaignScore { .. }
            | ScenarioExitDestination::CampaignVictoryContinue
    ) {
        return None;
    }
    movies.name(movies.find_index(basic.win.as_deref()?))
}

/// What a won campaign mission does once its score dialog returns.
#[derive(Debug)]
pub(crate) struct CampaignVictory {
    /// Fullscreen movies still to play in order.
    pub(crate) movies: VecDeque<String>,
    pub(crate) then: VictoryEnd,
}

#[derive(Debug)]
pub(crate) enum VictoryEnd {
    /// OneTimeOnly, or a map that cannot continue: return to the shell.
    Shell,
    /// EndOfGame: show credits, then return to the shell.
    Credits,
    /// Start the next campaign mission.
    NextMission {
        startup: Box<PreparedCampaignStartup>,
        rearm_initial_save: bool,
    },
    /// MapSelect failed initialization: show notice before retrying this map.
    MapSelectFailed(Box<PreparedCampaignStartup>),
}

/// MapSelect's result for the next scenario filename.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MapSelectPick {
    /// The chosen stage's `Scenario=` replaces the map.
    Next { scenario: String, stage: u16 },
    /// Keep and replay the current map.
    KeepCurrent,
    /// Initialization failed; show `MSG:UnableMapSelect`, then reload current map.
    InitFailed,
    /// SkipMapSelect found the saved stage but no matching destination.
    DestinationMissing,
    /// Missing stage choice after successful initialization.
    Fault(&'static str),
}

/// Stage sections MapSelect lists for one side (`1`, `2`, ... until first absent).
fn map_select_stages(mapsel: &IniFile, side: &str) -> Vec<String> {
    let Some(section) = mapsel.section(side) else {
        return Vec::new();
    };
    (1..=100)
        .map(|stage: u32| section.read_string(&stage.to_string(), "", MAP_SELECT_VALUE_CAPACITY))
        .take_while(|name| !name.is_empty())
        .collect()
}

/// Index of `side`'s MAPSELMD stage whose `Scenario=` matches `scenario`.
pub(crate) fn map_select_stage_of(mapsel: &IniFile, side: &str, scenario: &str) -> Option<u16> {
    map_select_stages(mapsel, side)
        .iter()
        .position(|stage| {
            map_select_value(mapsel, stage, "Scenario").eq_ignore_ascii_case(scenario)
        })
        .and_then(|index| u16::try_from(index).ok())
}

fn map_select_value(mapsel: &IniFile, section: &str, key: &str) -> String {
    mapsel
        .section(section)
        .map(|section| section.read_string(key, "", MAP_SELECT_VALUE_CAPACITY))
        .unwrap_or_default()
}

/// Resolve the next campaign scenario from `mapsel` for `side` and `current`.
pub(crate) fn map_select(
    mapsel: Option<&IniFile>,
    side: Option<&str>,
    current: &str,
    skip: Option<(u16, &str)>,
) -> MapSelectPick {
    if skip.is_some_and(|(_, next)| next.is_empty()) {
        return MapSelectPick::InitFailed;
    }
    let stages = match (mapsel, side) {
        (Some(mapsel), Some(side)) => map_select_stages(mapsel, side),
        _ => Vec::new(),
    };
    let Some(mapsel) = mapsel.filter(|_| !stages.is_empty()) else {
        return MapSelectPick::InitFailed;
    };
    let stage = match skip {
        Some((index, _)) => stages.get(usize::from(index)),
        None => stages.iter().find(|stage| {
            map_select_value(mapsel, stage, "Scenario").eq_ignore_ascii_case(current)
        }),
    };
    let Some(stage) = stage else {
        return MapSelectPick::InitFailed;
    };
    if skip.is_none() && map_select_value(mapsel, stage, "MapVQ").is_empty() {
        return MapSelectPick::KeepCurrent;
    }
    let choices = (0..=255u32)
        .map(|key| map_select_value(mapsel, stage, &key.to_string()))
        .filter(|choice| !choice.is_empty());
    for choice in choices {
        let Some((index, next)) = stages
            .iter()
            .enumerate()
            .find(|(_, stage)| stage.eq_ignore_ascii_case(&choice))
        else {
            return MapSelectPick::Fault("the MAPSELMD choice is no stage");
        };
        let scenario = map_select_value(mapsel, next, "Scenario");
        if let Some((_, desired)) = skip {
            if !scenario.eq_ignore_ascii_case(desired) {
                continue;
            }
        } else if scenario.is_empty() {
            return MapSelectPick::KeepCurrent;
        }
        return MapSelectPick::Next {
            scenario,
            stage: index as u16,
        };
    }
    if skip.is_some() {
        MapSelectPick::DestinationMissing
    } else {
        MapSelectPick::Fault("the current MAPSELMD stage has no choice")
    }
}

/// Branch taken after a campaign mission's victory score returns.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VictoryBranch {
    /// `[Basic] OneTimeOnly=yes`.
    Shell,
    /// `[Basic] EndOfGame=yes`.
    Credits,
    /// Continue via MapSelect.
    MapSelect,
}

/// Resolves the movie queue and post-movie branch from `[Basic]`.
pub(crate) fn victory_plan(
    basic: &crate::map::basic::BasicSection,
    movie: impl Fn(&str) -> Option<String>,
    final_movie: Option<String>,
) -> (VecDeque<String>, VictoryBranch) {
    let mut movies: VecDeque<String> = [&basic.post_score, &basic.pre_map_select]
        .into_iter()
        .filter_map(|name| movie(name.as_deref()?))
        .collect();
    let branch = if basic.one_time_only.unwrap_or(false) {
        VictoryBranch::Shell
    } else if basic.end_of_game.unwrap_or(false) {
        movies.extend(final_movie);
        VictoryBranch::Credits
    } else {
        VictoryBranch::MapSelect
    };
    (movies, branch)
}

/// With `[Basic] SkipMapSelect=yes`, global variable 1 selects
/// `AltNextScenario`, otherwise `NextScenario`.
pub(crate) fn skip_map_select_destination<'a>(
    basic: &'a crate::map::basic::BasicSection,
    globals: &[bool; crate::sim::trigger_runtime::SCENARIO_GLOBAL_COUNT],
) -> &'a str {
    if globals[1] {
        basic.alt_next_scenario.as_deref()
    } else {
        basic.next_scenario.as_deref()
    }
    .unwrap_or("")
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    const MAPSEL: &str = "\
[GDI]
1=ALL01
2=ALL02
3=ALL03
[ALL01]
Scenario=ALL01umd.MAP
MapVQ=GDIMAP01.VQA
2=ALL02
[ALL02]
Scenario=ALL02umd.MAP
MapVQ=GDIMAP01.VQA
5=ALL01
3=ALL03
[ALL03]
Scenario=ALL03umd.MAP
";

    fn pick(text: &str, side: &str, current: &str) -> MapSelectPick {
        map_select(Some(&IniFile::from_str(text)), Some(side), current, None)
    }

    #[test]
    fn the_stage_after_the_current_map_names_the_next_scenario() {
        assert_eq!(
            pick(MAPSEL, "GDI", "all01UMD.map"),
            MapSelectPick::Next {
                scenario: "ALL02umd.MAP".into(),
                stage: 1
            }
        );
        // The lowest-numbered choice wins, not the first written.
        assert_eq!(
            pick(MAPSEL, "GDI", "ALL02umd.MAP"),
            MapSelectPick::Next {
                scenario: "ALL03umd.MAP".into(),
                stage: 2
            }
        );
    }

    #[test]
    fn skip_map_select_destination_reads_global_one() {
        let basic =
            basic("SkipMapSelect=yes\nNextScenario=all02UMD.map\nAltNextScenario=all03UMD.map");
        let mut globals = [false; crate::sim::trigger_runtime::SCENARIO_GLOBAL_COUNT];
        globals[0] = true;
        assert_eq!(
            skip_map_select_destination(&basic, &globals),
            "all02UMD.map"
        );
        globals[1] = true;
        assert_eq!(
            skip_map_select_destination(&basic, &globals),
            "all03UMD.map"
        );
    }

    #[test]
    fn skip_map_select_uses_saved_stage_and_retained_destinations() {
        let previous = basic("NextScenario=all02UMD.map\nAltNextScenario=all03UMD.map");
        let mut basic = basic("SkipMapSelect=yes");
        basic.resolve_retained_destinations(&previous);
        let mapsel = IniFile::from_str(MAPSEL);
        assert_eq!(
            map_select(
                Some(&mapsel),
                Some("GDI"),
                "ALL03umd.MAP",
                Some((0, basic.next_scenario.as_deref().unwrap()))
            ),
            MapSelectPick::Next {
                scenario: "ALL02umd.MAP".into(),
                stage: 1
            }
        );
        assert_eq!(
            map_select(
                Some(&mapsel),
                Some("GDI"),
                "ALL01umd.MAP",
                Some((1, basic.alt_next_scenario.as_deref().unwrap()))
            ),
            MapSelectPick::Next {
                scenario: "ALL03umd.MAP".into(),
                stage: 2
            }
        );
        assert_eq!(
            map_select(
                Some(&mapsel),
                Some("GDI"),
                "ALL01umd.MAP",
                Some((u16::MAX, "ALL02umd.MAP"))
            ),
            MapSelectPick::InitFailed
        );
        assert_eq!(
            map_select(Some(&mapsel), Some("GDI"), "ALL01umd.MAP", Some((0, ""))),
            MapSelectPick::InitFailed
        );
        assert_eq!(
            map_select(
                Some(&mapsel),
                Some("GDI"),
                "ALL01umd.MAP",
                Some((0, "ALL03umd.MAP"))
            ),
            MapSelectPick::DestinationMissing
        );
    }

    #[test]
    fn next_scenario_readers_keep_native_capacity_and_fresh_defaults() {
        let parsed = basic(&format!(
            "NextScenario={}\nAltNextScenario=alt.MAP",
            "x".repeat(300)
        ));
        assert_eq!(parsed.next_scenario.as_ref().unwrap().len(), 259);
        assert_eq!(parsed.alt_next_scenario.as_deref(), Some("alt.MAP"));
        let defaults = basic("");
        assert_eq!(defaults.next_scenario, None);
        assert_eq!(defaults.alt_next_scenario, None);
    }

    #[test]
    fn failed_initialization_requires_a_notice_but_a_stage_without_vq_succeeds() {
        assert_eq!(
            pick(MAPSEL, "Nod", "ALL01umd.MAP"),
            MapSelectPick::InitFailed
        );
        assert_eq!(
            map_select(None, Some("GDI"), "ALL01umd.MAP", None),
            MapSelectPick::InitFailed
        );
        assert_eq!(pick(MAPSEL, "GDI", "OTHER.MAP"), MapSelectPick::InitFailed);
        let no_vq = MAPSEL.replace("MapVQ=GDIMAP01.VQA\n2=ALL02", "2=ALL02");
        assert_eq!(
            pick(&no_vq, "GDI", "ALL01umd.MAP"),
            MapSelectPick::KeepCurrent
        );
    }

    fn basic(text: &str) -> crate::map::basic::BasicSection {
        crate::map::basic::parse_basic_section(&IniFile::from_str(&format!("[Basic]\n{text}")))
    }

    fn catalog(name: &str) -> Option<String> {
        (!name.eq_ignore_ascii_case("<none>")).then(|| name.to_owned())
    }

    #[test]
    fn win_movie_uses_the_fixed_catalog_and_saved_basic_reader() {
        let Some(art) = crate::rules::retail_ini_fixture::retail_ini("artmd.ini") else {
            return;
        };
        let rules = crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::empty(),
            None,
            art,
            Default::default(),
            Default::default(),
        )
        .unwrap();
        let movie = rules.movies().name(0).expect("retail movie catalog");
        let basic = basic(&format!(
            "Win={}\nSkipScore=yes",
            movie.to_ascii_lowercase()
        ));
        let bytes = crate::util::save_codec::serialize(&basic).unwrap();
        let restored = crate::util::save_codec::deserialize(&bytes).unwrap();
        use crate::app::match_runtime::scenario_exit::ScenarioExitDestination;
        assert_eq!(
            win_movie(
                &ScenarioExitDestination::CampaignVictoryContinue,
                &restored,
                rules.movies()
            ),
            Some(movie),
            "SkipScore bypasses the dialog, not Win"
        );
        assert_eq!(
            win_movie(
                &ScenarioExitDestination::CampaignDefeat,
                &restored,
                rules.movies()
            ),
            None
        );
        assert_eq!(
            win_movie(
                &ScenarioExitDestination::CampaignVictoryContinue,
                &crate::map::basic::BasicSection::default(),
                rules.movies()
            ),
            None
        );
    }

    #[test]
    fn the_basic_flags_pick_the_victory_branch_after_the_movies() {
        let plan = |text: &str| victory_plan(&basic(text), catalog, Some("FINALE".into()));
        let (movies, branch) =
            plan("PostScore=A08_F00e\nPreMapSelect=PRE\nEndOfGame=yes\nOneTimeOnly=no");
        assert_eq!(Vec::from(movies), ["A08_F00e", "PRE", "FINALE"]);
        assert_eq!(branch, VictoryBranch::Credits);
        let (movies, branch) = plan("PostScore=<none>\nEndOfGame=yes\nOneTimeOnly=yes");
        assert!(movies.is_empty());
        assert_eq!(branch, VictoryBranch::Shell);
        assert_eq!(plan("SkipMapSelect=yes").1, VictoryBranch::MapSelect);
        assert_eq!(
            plan("SkipMapSelect=no\nEndOfGame=no").1,
            VictoryBranch::MapSelect
        );
    }
}
