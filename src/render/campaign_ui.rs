//! Fixed campaign UI colors. The decoration ramps have their own hues:
//! changing an objective's lightness must not change the frame or map art.
use crate::rules::{
    ini_parser::IniFile,
    ruleset::{RuleSet, SideIdx},
};
use crate::sim::scenario_session_state::ScenarioGameMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub label: [u8; 3],
    pub accent: [u8; 3],
    pub dark: [u8; 3],
    pub tab: [u8; 3],
    pub edge: [u8; 3],
    pub line: [u8; 3],
}
impl Theme {
    // The unthemed wide layout uses the stock red housing with a subdued frame.
    pub const CLASSIC: Self = Self {
        label: [238, 230, 212],
        accent: [178, 24, 20],
        dark: [96, 12, 10],
        tab: [128, 16, 14],
        edge: [190, 40, 34],
        line: [92, 40, 36],
    };
    fn for_side(side: u8) -> Option<Self> {
        let [label, accent, dark, tab, edge, line] = match side {
            0 => [
                [150, 206, 255],
                [46, 122, 222],
                [16, 46, 100],
                [26, 76, 156],
                [96, 166, 244],
                [44, 66, 104],
            ],
            2 => [
                [206, 155, 251],
                [152, 66, 216],
                [60, 22, 94],
                [98, 38, 142],
                [188, 116, 242],
                [80, 48, 104],
            ],
            3 => [
                [106, 230, 211],
                [26, 178, 162],
                [8, 74, 68],
                [14, 114, 106],
                [84, 222, 204],
                [38, 86, 82],
            ],
            1 => [
                [255, 128, 123],
                [178, 24, 20],
                [96, 12, 10],
                [128, 16, 14],
                [190, 40, 34],
                [92, 40, 36],
            ],
            _ => return None,
        };
        Some(Self {
            label,
            accent,
            dark,
            tab,
            edge,
            line,
        })
    }

    fn resolve(rules: &RuleSet, side: SideIdx) -> Option<Self> {
        let name = rules.side_name(side)?;
        if ["Civilian", "Neutral", "Special", "Mutant"]
            .iter()
            .any(|id| name.eq_ignore_ascii_case(id))
        {
            return None;
        }
        Self::for_side(side.0)
    }

    /// Full_Init 0x687874 reads Basic.Player before the scenario is installed.
    /// The map's Country section can override the shell roster (notably Player).
    pub fn loading(rules: &RuleSet, ini: &IniFile) -> Option<Self> {
        let player = ini.section("Basic")?.read_name("Player", 32)?;
        let country = ini
            .section(player)?
            .read_name("Country", 128)
            .unwrap_or(player);
        let side = match ini.section(country).and_then(|s| s.read_name("Side", 128)) {
            Some(name) => rules.side_index(name)?,
            None => rules.country_side_index(country)?,
        };
        Self::resolve(rules, side)
    }

    pub fn battlefield(mode: ScenarioGameMode, rules: &RuleSet, country: &str) -> Option<[f32; 3]> {
        if mode != ScenarioGameMode::Campaign {
            return None;
        }
        let theme = Self::resolve(rules, rules.country_side_index(country)?)?;
        Some(theme.label.map(|v| f32::from(v) / 255.))
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn campaign_modernization_player_country_and_mode() {
    use ScenarioGameMode::*;
    // ALL05UMD, SOV02SMD and SOV07TMD name a house whose country is Player.
    for (side, label) in [
        ("GDI", [150, 206, 255]),
        ("Nod", [255, 128, 123]),
        ("ThirdSide", [206, 155, 251]),
        ("Fourth", [106, 230, 211]),
    ] {
        let map = IniFile::from_str(&format!(
            "[Basic]\nPlayer=Player House\n[Player House]\nCountry=Player\n[Countries]\n0=Player\n[Sides]\nGDI=Americans\nNod=Russians\nThirdSide=YuriCountry\nFourth=Custom\n[Player]\nSide={side}\n"
        ));
        let rules = RuleSet::from_ini(&map).unwrap();
        assert_eq!(Theme::loading(&rules, &map).map(|t| t.label), Some(label));
        assert_eq!(
            Theme::battlefield(Campaign, &rules, "Player"),
            Some(label.map(|v| f32::from(v) / 255.))
        );
        for mode in [Skirmish, Lan, Wol] {
            assert_eq!(Theme::battlefield(mode, &rules, "Player"), None);
        }
        assert_eq!(Theme::battlefield(Campaign, &rules, "Missing"), None);
        assert_eq!(
            Theme::loading(&rules, &IniFile::from_str("[Basic]\nPlayer=Missing\n")),
            None
        );
    }
}
