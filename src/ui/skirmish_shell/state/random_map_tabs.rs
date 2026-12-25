//! VERA's tabs of the Generate Map dialog `0x105`; gamemd's dialog has one
//! page.
//!
//! The Map tab is the original dialog's six rows. Every other tab fills the
//! same seven rows with one group of VERA's options: its sliders
//! ([`AdvancedField`]) and its choices and tools ([`ExtrasRow`]), each on
//! exactly one tab, so no tab pages or scrolls.

use crate::map::rmg::extras::Extra;

use super::super::layout::AdvancedField;
use super::random_map_extras::{ExtrasAction, ExtrasRow};
use super::random_map_setup::RandomMapSetupModalState;

/// A tab of the dialog, in the order the tab strip shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RandomMapTab {
    /// The original six rows: terrain type, time, climate, size,
    /// resources and players.
    #[default]
    Map,
    /// The ground: water, hills, plateaus, the ways between them, the trees
    /// and the ore.
    Land,
    /// The towns and what goes round them.
    Towns,
    /// The neutral buildings and units, and their damage.
    Neutral,
    /// The choices about the match and the light.
    Extras,
    /// The tools that share or keep the map.
    Share,
}

/// What one row of a tab other than the Map tab is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabRow {
    Slider(AdvancedField),
    Entry(ExtrasRow),
}

const LAND: [TabRow; 7] = [
    TabRow::Slider(AdvancedField::Water),
    TabRow::Slider(AdvancedField::Hills),
    TabRow::Slider(AdvancedField::PlateauSize),
    TabRow::Slider(AdvancedField::Accessibility),
    TabRow::Slider(AdvancedField::Vegetation),
    TabRow::Slider(AdvancedField::OreFields),
    TabRow::Entry(ExtrasRow::Choice(Extra::OreVariant)),
];
const TOWNS: [TabRow; 7] = [
    TabRow::Slider(AdvancedField::Buildings),
    TabRow::Entry(ExtrasRow::Choice(Extra::TownVariant)),
    TabRow::Entry(ExtrasRow::Choice(Extra::TownStyle)),
    TabRow::Entry(ExtrasRow::Choice(Extra::Countryside)),
    TabRow::Entry(ExtrasRow::Choice(Extra::Landmark)),
    TabRow::Entry(ExtrasRow::Choice(Extra::Fences)),
    TabRow::Entry(ExtrasRow::Choice(Extra::Roads)),
];
const NEUTRAL: [TabRow; 7] = [
    TabRow::Slider(AdvancedField::TechBuildings),
    TabRow::Slider(AdvancedField::Derelicts),
    TabRow::Slider(AdvancedField::Damage),
    TabRow::Entry(ExtrasRow::Choice(Extra::Ruins)),
    TabRow::Slider(AdvancedField::Civilians),
    TabRow::Slider(AdvancedField::Animals),
    TabRow::Slider(AdvancedField::Wild),
];
const EXTRAS: [TabRow; 5] = [
    TabRow::Entry(ExtrasRow::Choice(Extra::BaseRoom)),
    TabRow::Entry(ExtrasRow::Choice(Extra::SeaAccess)),
    TabRow::Entry(ExtrasRow::Choice(Extra::FairTech)),
    TabRow::Entry(ExtrasRow::Choice(Extra::CentreGems)),
    TabRow::Entry(ExtrasRow::Choice(Extra::Mood)),
];
const SHARE: [TabRow; 4] = [
    TabRow::Entry(ExtrasRow::Action(ExtrasAction::CopyCode)),
    TabRow::Entry(ExtrasRow::Action(ExtrasAction::PasteCode)),
    TabRow::Entry(ExtrasRow::Action(ExtrasAction::PreviousMap)),
    TabRow::Entry(ExtrasRow::Action(ExtrasAction::SavePreset)),
];

impl RandomMapTab {
    /// Every tab, in strip order.
    pub const ALL: [Self; 6] = [
        Self::Map,
        Self::Land,
        Self::Towns,
        Self::Neutral,
        Self::Extras,
        Self::Share,
    ];

    /// The tab's rows top down; the Map tab's are the original controls,
    /// which the dialog lays out itself.
    pub const fn rows(self) -> &'static [TabRow] {
        match self {
            Self::Map => &[],
            Self::Land => &LAND,
            Self::Towns => &TOWNS,
            Self::Neutral => &NEUTRAL,
            Self::Extras => &EXTRAS,
            Self::Share => &SHARE,
        }
    }

    /// The tab's caption: a string-table key and its English.
    pub const fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Map => ("VERA:RandomMapTabMap", "Map"),
            Self::Land => ("VERA:RandomMapTabLand", "Land"),
            Self::Towns => ("VERA:RandomMapTabTowns", "Towns"),
            Self::Neutral => ("VERA:RandomMapTabNeutral", "Neutral"),
            Self::Extras => ("VERA:RandomMapTabExtras", "Extras"),
            Self::Share => ("VERA:RandomMapTabShare", "Share"),
        }
    }

    /// The tab's status-line help.
    pub const fn help(self) -> &'static str {
        match self {
            Self::Map => "VERA:RandomMapTabMapHelp",
            Self::Land => "VERA:RandomMapTabLandHelp",
            Self::Towns => "VERA:RandomMapTabTownsHelp",
            Self::Neutral => "VERA:RandomMapTabNeutralHelp",
            Self::Extras => "VERA:RandomMapTabExtrasHelp",
            Self::Share => "VERA:RandomMapTabShareHelp",
        }
    }

    /// The tab's place in the strip, from 0.
    pub const fn index(self) -> usize {
        self as usize
    }
}

impl RandomMapSetupModalState {
    /// What row `row` of the tab on show is; none on the Map tab, whose
    /// rows are the original controls, or past the tab's rows.
    pub fn tab_row(&self, row: usize) -> Option<TabRow> {
        self.tab.rows().get(row).copied()
    }

    /// The slider at row `row` of the tab on show.
    pub fn tab_slider(&self, row: usize) -> Option<AdvancedField> {
        match self.tab_row(row)? {
            TabRow::Slider(field) => Some(field),
            TabRow::Entry(_) => None,
        }
    }

    /// The row of the tab on show that holds slider `field`.
    pub fn slider_row(&self, field: AdvancedField) -> Option<usize> {
        self.tab
            .rows()
            .iter()
            .position(|row| *row == TabRow::Slider(field))
    }
}
