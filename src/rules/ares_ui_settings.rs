//! Ares 3.0 uimd.ini `[UISettings]` campaign buttons: the campaigns the
//! campaign menu `0x94` offers as emblems (`ui::campaign_shell` places them).
//!
//! `Ares::UISettings::Load` (Ares.dll 10005990, from hook 0x5FACDF in
//! OptionsClass::ReadFromINI 0x5FA620) reads `Campaign1` to `Campaign4` once
//! from the opened uimd.ini; a missing file reads as an empty one. The list
//! mode keys (`CampaignList`, `CampaignListSize`, `ShowSummary`,
//! `ShowDebugCampaigns`) are not read: VERA always shows the emblems
//! (residual R1 in docs/ares-sidebar-ui-hooks.md).
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::truncate_native_bytes;

/// `Ares::readBuffer`: every key is read into its 0x800 bytes.
const READ_BUFFER: usize = 0x800;
/// `CampaignData::Battle` is `char[0x18]`, `Subline` and `ToolTip` are
/// `char[0x20]`; `AresCRT::strCopy` keeps one byte fewer.
const BATTLE_LEN: usize = 0x17;
const TEXT_LEN: usize = 0x1F;

/// One campaign's defaults (static table Ares.dll 10094058).
struct CampaignDefault {
    subline: &'static str,
    palette: &'static str,
    image: &'static str,
    battle: &'static str,
}

const DEFAULTS: [CampaignDefault; 4] = [
    CampaignDefault {
        subline: "STT:AlliedCampaignIcon",
        palette: "FSALG.PAL",
        image: "FSALG.SHP",
        battle: "ALL1",
    },
    CampaignDefault {
        subline: "STT:SovietCampaignIcon",
        palette: "FSSLG.PAL",
        image: "FSSLG.SHP",
        battle: "SOV1",
    },
    CampaignDefault {
        subline: "STT:CampaignAnimTutorial",
        palette: "FSBCLG.PAL",
        image: "",
        battle: "TUT1",
    },
    CampaignDefault {
        subline: "",
        palette: "",
        image: "",
        battle: "",
    },
];

/// One `CampaignN` (`Ares::UISettings::CampaignData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignButton {
    battle: String,
    image: String,
    palette: String,
    subline: String,
    tooltip: String,
    valid: bool,
}

impl CampaignButton {
    /// `Campaign{number}` and its `.Image`, `.Palette`, `.Subline` and
    /// `.Tooltip`, in Ares's order. Ares copies a field only when ReadString
    /// returns nonzero, so an empty read leaves the zeroed field empty.
    /// `image_loads` answers `FileSystem::LoadSHPFile` for the image.
    fn read(
        section: &IniSection,
        number: usize,
        defaults: &CampaignDefault,
        image_loads: &impl Fn(&str) -> bool,
    ) -> Self {
        let name = format!("Campaign{number}");
        let read = |key: &str, default: &str| section.read_string(key, default, READ_BUFFER);
        let battle = truncate_native_bytes(&read(&name, defaults.battle), BATTLE_LEN).to_owned();
        let image = read(&format!("{name}.Image"), defaults.image);
        // CustomPalette::LoadFromINI (Constructs.cpp) loads the name as read.
        // Residual: it would turn `~~~` into the startup theater's
        // extension, which the shell has none of; VERA looks the name up as
        // written, so such a palette falls back to SHELL.PAL.
        let palette = read(&format!("{name}.Palette"), defaults.palette);
        let subline = truncate_native_bytes(
            &read(&format!("{name}.Subline"), defaults.subline),
            TEXT_LEN,
        )
        .to_owned();
        // The tooltip defaults to the subline already copied.
        let tooltip =
            truncate_native_bytes(&read(&format!("{name}.Tooltip"), &subline), TEXT_LEN).to_owned();
        // `Valid`: the image loaded, and a Battle that is not `no`.
        let valid = !image.is_empty()
            && image_loads(&image)
            && !battle.is_empty()
            && !battle.eq_ignore_ascii_case("no");
        Self {
            battle,
            image,
            palette,
            subline,
            tooltip,
            valid,
        }
    }

    /// `CampaignN`: the `[Battles]` ID the emblem starts.
    pub fn battle(&self) -> &str {
        &self.battle
    }

    /// `CampaignN.Image`: the emblem's SHP file.
    pub fn image(&self) -> &str {
        &self.image
    }

    /// `CampaignN.Palette`: the palette file its frames are drawn through;
    /// empty for none.
    pub fn palette(&self) -> &str {
        &self.palette
    }

    /// `CampaignN.Subline`: the label of the caption under the emblem.
    pub fn subline(&self) -> &str {
        &self.subline
    }

    /// `CampaignN.Tooltip`: the label of the emblem's status help; empty for
    /// none.
    pub fn tooltip(&self) -> &str {
        &self.tooltip
    }

    /// Whether the menu can offer it (`CampaignData::Valid`).
    pub fn valid(&self) -> bool {
        self.valid
    }
}

/// `[UISettings]` `Campaign1` to `Campaign4` (`Ares::UISettings::Campaigns`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignButtons([CampaignButton; 4]);

impl CampaignButtons {
    /// From the bytes of uimd.ini, or Ares's defaults without the file.
    pub fn from_uimd_bytes(bytes: Option<&[u8]>, image_loads: impl Fn(&str) -> bool) -> Self {
        let ini = bytes
            .map(IniFile::from_bytes)
            .transpose()
            .unwrap_or_else(|error| {
                log::warn!("Could not parse UIMD.INI for the campaign buttons: {error}");
                None
            });
        let section = match &ini {
            Some(ini) => ini.section_or_empty("UISettings"),
            None => IniSection::empty(),
        };
        Self::from_section(section, image_loads)
    }

    pub fn from_section(section: &IniSection, image_loads: impl Fn(&str) -> bool) -> Self {
        Self(std::array::from_fn(|index| {
            CampaignButton::read(section, index + 1, &DEFAULTS[index], &image_loads)
        }))
    }

    /// `Campaign{index + 1}`.
    pub fn button(&self, index: usize) -> Option<&CampaignButton> {
        self.0.get(index)
    }

    /// Which of the four are valid.
    pub fn valid(&self) -> [bool; 4] {
        self.0.each_ref().map(CampaignButton::valid)
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn a_configured_third_campaign_is_valid_and_the_defaults_keep_allied_and_soviet() {
        let uimd = b"[UISettings]\n\
            Campaign3=YURI1\n\
            Campaign3.Image=FSYLG.SHP\n\
            Campaign3.Subline=STT:YuriCampaignIcon_TooLongForTheField\n\
            Campaign4.Image=FSALG.SHP\n";
        let shipped = |name: &str| ["FSALG.SHP", "FSSLG.SHP", "FSYLG.SHP"].contains(&name);
        let buttons = CampaignButtons::from_uimd_bytes(Some(uimd), shipped);
        assert_eq!(
            buttons.valid(),
            [true, true, true, false],
            "no Battle for 4"
        );
        let allied = buttons.button(0).unwrap();
        assert_eq!(
            (allied.battle(), allied.image(), allied.palette()),
            ("ALL1", "FSALG.SHP", "FSALG.PAL")
        );
        assert_eq!(allied.tooltip(), "STT:AlliedCampaignIcon");
        let third = buttons.button(2).unwrap();
        assert_eq!(third.battle(), "YURI1");
        // char[0x20]: 31 characters, and the tooltip takes the cut subline.
        assert_eq!(third.subline(), "STT:YuriCampaignIcon_TooLongFor");
        assert_eq!(third.tooltip(), third.subline());
        assert_eq!(third.palette(), "FSBCLG.PAL");

        let missing = CampaignButtons::from_uimd_bytes(Some(uimd), |name| name != "FSYLG.SHP");
        assert_eq!(
            missing.valid(),
            [true, true, false, false],
            "image not shipped"
        );
        let without_file = CampaignButtons::from_uimd_bytes(None, |_| true);
        assert_eq!(without_file.valid(), [true, true, false, false]);
    }
}
