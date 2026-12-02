//! Ares's campaign list (uimd.ini `[UISettings]` `CampaignList=yes`): dialog
//! `0x94` lists the campaigns by their `Description` in place of the emblems.
//!
//! `Interface::updateMenu` (Ares.dll 10065F50, hook 0x6226EE) hides the four
//! emblems, shows the list `0x455` and Load `0x40E` with the caption
//! `GUI:PlayMission`, turns the Allied caption `0x7A7` into the list's
//! heading and the Soviet caption `0x7A8` into the summary, and moves them,
//! the slider and its labels to fixed dialog pixels ([`ListLayout`]). Hook
//! 0x52F00B fills the list with every visible campaign, selects none and
//! disables Load; a selection change (hook 0x52EC18) plays the campaign's
//! `HoverSound`, shows its `Summary` and enables Load, which starts the
//! selected campaign (hook 0x52ED21, into gamemd's Load path 0x52ECF1).

use super::{CAMPAIGN_LIST, CAMPAIGN_PAGE, DIFFICULTY_SLIDER, LOAD_BUTTON};
use crate::rules::ares_ui_settings::CampaignListSettings;
use crate::rules::campaigns::CampaignRegistry;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::menu_page::{MenuPageButtonSpec, MenuPageSpec};
use vera20k_gui::shell::list::list_box_rect;
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};

/// The right panel with Load, which Ares shows and captions
/// `GUI:PlayMission`; template top DLU 122, status help
/// `STT:CampaignButtonLoad` (0x00604120).
pub const PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[MenuPageButtonSpec::new(
        LOAD_BUTTON,
        122,
        "GUI:PlayMission",
        "STT:CampaignButtonLoad",
    )],
    ..CAMPAIGN_PAGE
};

/// The campaigns the list shows: each visible one (hook 0x52F00B,
/// `CampaignExt::ExtData::IsVisible`: not `DebugOnly`, or with
/// `ShowDebugCampaigns`) in `CampaignClass::Array` order, a row's item data
/// its index there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AresCampaignList {
    settings: CampaignListSettings,
    campaigns: Vec<usize>,
}

impl AresCampaignList {
    pub fn new(settings: CampaignListSettings, campaigns: Option<&CampaignRegistry>) -> Self {
        let campaigns = campaigns
            .into_iter()
            .flat_map(CampaignRegistry::iter)
            .enumerate()
            .filter(|(_, campaign)| !campaign.debug_only() || settings.show_debug())
            .map(|(index, _)| index)
            .collect();
        Self {
            settings,
            campaigns,
        }
    }

    /// The registry index of the campaign in each row.
    pub fn campaigns(&self) -> &[usize] {
        &self.campaigns
    }

    /// The registry index of row `row`'s campaign (its item data).
    pub fn campaign(&self, row: usize) -> Option<usize> {
        self.campaigns.get(row).copied()
    }

    /// Whether the summary shows (`ShowSummary`).
    pub fn shows_summary(&self) -> bool {
        self.settings.show_summary()
    }

    /// The list `0x455`, its rows the campaigns, none selected, with its
    /// status help (0x00604120).
    pub fn node(&self) -> NodeSpec {
        let rows = i32::try_from(self.campaigns.len()).unwrap_or(i32::MAX);
        NodeSpec::new(NodeKind::List)
            .id(CAMPAIGN_LIST.into())
            .tooltip("STT:CampaignList")
            .with(Prop::RowCount, Value::Int(rows))
    }
}

/// `DialogConstants::WorkAreaWidth`: the 800-wide dialog left of its
/// right panel.
const WORK_AREA_WIDTH: i32 = 632;
const INITIAL_HEIGHT: i32 = 40;
const ITEM_HEIGHT: i32 = 19;
const SLIDER_WIDTH: i32 = 272;

/// Where `updateMenu`'s list branch moves `0x94`'s controls: dialog client
/// pixels, with no screen-size offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListLayout {
    /// The Allied caption `0x7A7`, `GUI:SelectCampaign`.
    pub caption: RectPx,
    /// The list's window.
    pub list: RectPx,
    pub slider: RectPx,
    /// `0x71E`, `GUI:Difficulty`.
    pub difficulty_label: RectPx,
    /// `0x670`, the slider position's name.
    pub difficulty_value: RectPx,
    /// The Soviet caption `0x7A8`, seven lines of summary; hidden with
    /// `ShowSummary=no`.
    pub summary: Option<RectPx>,
}

impl ListLayout {
    /// `CampaignListSize` rows; a list showing fewer campaigns than it holds
    /// makes way for its scrollbar.
    pub fn new(list: &AresCampaignList) -> Self {
        let rows = list.settings.rows();
        let visible = i32::try_from(list.campaigns.len()).unwrap_or(i32::MAX);
        let scrollbar = if visible <= rows { 2 } else { 12 };
        let width = 60 * WORK_AREA_WIDTH / 100;
        let left = (WORK_AREA_WIDTH - width) / 2;
        let height = 2 + ITEM_HEIGHT * rows;
        let slider_left = (WORK_AREA_WIDTH - SLIDER_WIDTH) / 2;
        let slider_top = INITIAL_HEIGHT + height + 59;
        let label = |x| RectPx::new(x, slider_top + 26, SLIDER_WIDTH / 2, 20);
        Self {
            caption: RectPx::new(left, INITIAL_HEIGHT, width, 20),
            list: RectPx::new(left, INITIAL_HEIGHT + 30, width - scrollbar, height),
            slider: RectPx::new(slider_left, slider_top, SLIDER_WIDTH, 22),
            difficulty_label: label(slider_left),
            difficulty_value: label(WORK_AREA_WIDTH / 2),
            summary: list
                .shows_summary()
                .then(|| RectPx::new(left, slider_top + 65, width, 120)),
        }
    }

    /// VERA: every window `by` authored pixels to the left, as a wide page
    /// has them.
    pub(super) fn move_left(&mut self, by: i32) {
        let windows = [
            &mut self.caption,
            &mut self.list,
            &mut self.slider,
            &mut self.difficulty_label,
            &mut self.difficulty_value,
        ];
        for window in windows.into_iter().chain(&mut self.summary) {
            window.x -= by;
        }
    }

    /// The window of the list's or the slider's node.
    pub fn control_rect(&self, id: u16) -> Option<RectPx> {
        match id {
            CAMPAIGN_LIST => Some(list_box_rect(self.list)),
            DIFFICULTY_SLIDER => Some(self.slider),
            _ => None,
        }
    }
}

vera20k_gui::scaled_rects!(ListLayout {
    caption,
    list,
    slider,
    difficulty_label,
    difficulty_value,
    summary
});
