//! Phobos weeds counter on the sidebar.
//!
//! The third branch of `CreditsClass_GraphicLogic_HarvesterCounter @
//! 0x4A25E0` (`src/Misc/Hooks.UI.cpp:175-190`): the local player's stored weed
//! total as a bare `%d` beside the credits counter.
//!
//! Sources:
//! - `uimd.ini [Sidebar] WeedsCounter.Show` (`Phobos.INI.cpp:186`), default no.
//! - `[Phobos] ShowWeedsCounter` (`Phobos.INI.cpp:110`), whose read default is
//!   yes (the static initializer at `:71` is overwritten).
//! - `rulesmd.ini [<SIDE>] Sidebar.WeedsCounter.Offset` and `.Color`
//!   (`Ext/Side/Body.cpp:39-40`, defaults `Body.h:66-67`).
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on app/, render/, ui/, sim/ or audio/.

use crate::rules::ini_parser::IniSection;

/// `uimd.ini [Sidebar] WeedsCounter.*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WeedsCounterUi {
    /// `WeedsCounter.Show=`, default no (`ReadBool(..., false)`).
    pub show: bool,
}

impl WeedsCounterUi {
    pub fn from_ini(ini: &crate::rules::ini_parser::IniFile) -> Self {
        ini.section("Sidebar")
            .map(Self::from_section)
            .unwrap_or_default()
    }

    pub fn from_section(section: &IniSection) -> Self {
        Self {
            show: section.read_bool("WeedsCounter.Show", false),
        }
    }
}

/// `rulesmd.ini [<SIDE>] Sidebar.WeedsCounter.*` (`Ext/Side/Body.cpp:39-40`,
/// types at `Body.h:35-36`, defaults at `:66-67`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WeedsCounterSideSettings {
    /// `Sidebar.WeedsCounter.Offset=`, `Valueable<Point2D>`, default `0,0`.
    pub offset: [i32; 2],
    /// `Sidebar.WeedsCounter.Color=`, `Nullable<ColorStruct>`: unset falls back
    /// to `Drawing::TooltipColor` at the draw. This branch has one colour.
    pub color: Option<[u8; 3]>,
}

impl WeedsCounterSideSettings {
    pub fn from_section(section: &IniSection) -> Self {
        let defaults = Self::default();
        Self {
            offset: section
                .read_int_fields_complete::<2>("Sidebar.WeedsCounter.Offset", 2048)
                .unwrap_or(defaults.offset),
            color: section.read_phobos_nullable_color("Sidebar.WeedsCounter.Color", None),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn the_uimd_switch_defaults_off() {
        assert!(!WeedsCounterUi::default().show);
        let ini = crate::rules::ini_parser::IniFile::from_str("[Sidebar]\nWeedsCounter.Show=yes\n");
        assert!(WeedsCounterUi::from_ini(&ini).show);
    }

    #[test]
    fn side_offset_and_colour_follow_the_native_nullable_read() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[GDI]\nSidebar.WeedsCounter.Offset=10,-4\n\
             Sidebar.WeedsCounter.Color=255,128,0\n",
        );
        let side = WeedsCounterSideSettings::from_section(ini.section("GDI").unwrap());
        assert_eq!(side.offset, [10, -4]);
        assert_eq!(side.color, Some([255, 128, 0]));

        let bare = WeedsCounterSideSettings::from_section(&IniSection::new("GDI".into()));
        assert_eq!(bare.offset, [0, 0]);
        assert_eq!(bare.color, None);
    }
}
