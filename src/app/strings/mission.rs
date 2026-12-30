//! Companion text for standalone maps that refer to strings their download
//! does not include. Identify the published edition by its bytes so renamed
//! downloads and saves work, and a different map cannot inherit its labels.

use crate::assets::csf_file::ScenarioText;
use crate::map::source::LoadedMapSource;

const NACHT: &str = "1fa5fecd188041fa642f44bab3d04eaa15655051c58abbc6c4836e1e39138bcd";
const ESCAPE: &str = "6123eb233a210f41134837c52297f3999b263678a36791026b655020d6204ea7";

pub(super) fn for_map(source: Option<&LoadedMapSource>) -> Option<ScenarioText> {
    match source?.physical_identity()?.1 {
        NACHT => Some(nacht),
        ESCAPE => Some(escape),
        _ => None,
    }
}

fn nacht(key: &str) -> Option<String> {
    match key {
        "BossWave" => Some("Boss wave".into()),
        "V3 Unlocked" => Some(key.into()),
        _ => {
            let text = key.strip_prefix("NOSTR:")?;
            if let Some(n) = text.strip_prefix("Wave")
                && n.len() == 3
                && n.bytes().all(|b| b.is_ascii_digit())
            {
                return Some(format!("Wave {n}"));
            }
            Some(text.into())
        }
    }
}

fn escape(key: &str) -> Option<String> {
    // Some secret rooms use personal taunts as the message itself. Keep
    // the gameplay feedback without repeating them or the edited hero name.
    let text = match key {
        "Zombie_Escape_By" => "Zombie Escape by",
        "Isabella_and_Neger" => "Isabella and Neger",
        "Map_author_Neger_Isabella" => "Map by Neger and Isabella",
        "NEW_OBJECTIVE" => "New objective",
        "Tanya_is_dead__mission_failed" => "Tanya has died. Mission failed.",
        "Revive_players_at_hospital" => "Revive players at the hospital.",
        "Turn_on_Power_1_/_2" => "Turn on power (1/2)",
        "Turn_on_Power_2_/_2" => "Turn on power (2/2)",
        "Turn_on_all_3_Power_plants" => "Turn on all three power plants.",
        "You_have_finally_Escaped" => "You escaped!",
        "Hold_on..........." => "Hold on...",
        "Get_to_the_Choppa" => "Get to the choppa!",
        "Get_to_the_chopper" => "Get to the chopper!",
        "Bryan_Vahey-Iam_a_Pro_Player" => "Bryan Vahey - I'm a pro player!",
        "HE666LL" => "Boss",
        "GDI Gayte" => "Gate",
        "Name:SNIPER" => "Sniper",
        "Name:SVANTE" => "Svante",
        "Name:BRYAN" => "Bryan Vahey",
        "Name:NEGER" => "Neger",
        "Name:HITLER" => "Hitler",
        "Name:SELMA" => "Selma",
        "NoReviveAnimBuilding" => "No revives",
        // The trigger stores at most 31 characters of the label.
        "DEBUG_Disable_O1_Tanya_death_ch" => "DEBUG Tanya death check disabled",
        "DEBUG_Enable_all_gates_and_ligh" => "DEBUG All gates and lights enabled",
        "Stallone Abilities" | "Tanya Abilities" | "Boris Abilities" | "Isabella" | "Stallone"
        | "Jill" | "Timmy" | "Raver" | "KikeMataMitos" | "Karma" | "Veterancy" => key,
        _ if key.starts_with("Arnold Schwarze") => "Arnold",
        _ if key.starts_with("Youre_") || key.starts_with("Neger-Bryan_") => "Try again!",
        "Absolutely_correct"
        | "Armor_Crate"
        | "COW_IS_FRIEND"
        | "Dance_for_freedom"
        | "GO_GAY_NOT_VEGAN"
        | "Go_to_the_radio_tower"
        | "Good_job"
        | "Hard_Difficulty_OFF"
        | "Hard_Difficulty_ON"
        | "I_am_a_Pro"
        | "KikeMataMitos_Presenta"
        | "No_crate_for_you_today"
        | "Perfectly_executed"
        | "Pop_quiz"
        | "Run_to_the_Hills"
        | "Save_Tanya"
        | "Save_Timmy"
        | "Subscribe_to_Kikematamitos"
        | "Subscribe_to_Star_Tube"
        | "They_Are_Coming!"
        | "Turn_off_the_alarm"
        | "Watch_Out!"
        | "Well_done_chief" => return Some(key.replace('_', " ")),
        _ if key.starts_with("DEBUG_") => {
            return Some(key.replace('_', " "));
        }
        _ => return None,
    };
    Some(text.into())
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::app::strings::Strings;
    use crate::assets::csf_file::{test_csf, type_ui_name};

    fn source(digest: &str) -> LoadedMapSource {
        LoadedMapSource::Loose {
            path: "renamed.yrm".into(),
            payload_len: 1,
            source_sha256: digest.into(),
            cache_lease: Default::default(),
        }
    }

    #[test]
    fn mission_text_follows_the_download_and_resets_on_the_next_load() {
        let mut strings = Strings::new(None);
        let mut table = test_csf(&[("VOX:vkirsea", "Airship reporting")]);
        let objective = "NOSTR:Turn On The Power";
        strings.install_world(Some(table.clone()), Some(&source(NACHT)));
        assert_eq!(strings.text(objective), "Turn On The Power");
        assert_eq!(strings.text("VOX:vkirsea"), "Airship reporting");
        for n in 0..=50 {
            assert_eq!(
                strings.text(&format!("NOSTR:Wave{n:03}")),
                format!("Wave {n:03}")
            );
        }
        assert_eq!(strings.text("BossWave"), "Boss wave");
        assert_eq!(strings.text("Save_Tanya"), "MISSING:'Save_Tanya'");

        table = strings.table().unwrap().clone();
        strings.install_world(Some(table), Some(&source(ESCAPE)));
        assert_eq!(strings.text("Zombie_Escape_By"), "Zombie Escape by");
        assert_eq!(strings.text("Save_Tanya"), "Save Tanya");
        assert_eq!(strings.text("Turn_on_Power_1_/_2"), "Turn on power (1/2)");
        assert_eq!(strings.text("Turn_on_Power_2_/_2"), "Turn on power (2/2)");
        assert_eq!(type_ui_name(Some("GDI Gayte"), strings.table()), "Gate");
        assert_eq!(strings.text("Youre_wrong"), "Try again!");
        assert_eq!(strings.text(objective), "MISSING:'NOSTR:Turn On The Power'");
        assert_eq!(strings.text("TXT_UNKNOWN"), "MISSING:'TXT_UNKNOWN'");

        strings.install_world(strings.table().cloned(), Some(&source(&"0".repeat(64))));
        assert_eq!(strings.text("Save_Tanya"), "MISSING:'Save_Tanya'");
    }

    #[test]
    fn mission_text_only_fills_missing_display_strings() {
        let mut csf = test_csf(&[("Save_Tanya", "Rescue Tanya")]);
        csf.set_scenario_text(for_map(Some(&source(ESCAPE))));
        assert_eq!(csf.text("Save_Tanya"), "Rescue Tanya");
        assert_eq!(csf.get("Save_Timmy"), None);
        csf.set_fallback("Save_Timmy", "Rescue Timmy");
        assert_eq!(csf.text("Save_Timmy"), "Rescue Timmy");
        csf.set_override("Save_Timmy", "Rette Timmy");
        assert_eq!(csf.text("Save_Timmy"), "Rette Timmy");
        csf.clear_localization();
        assert_eq!(csf.text("Save_Timmy"), "Save Timmy");
        assert_eq!(csf.raw_entry("Save_Timmy"), None);
    }
}
