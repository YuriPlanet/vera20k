//! Shell navigation chrome owner (`ShellChromeOwner`) and `ShellSlideKind`.
//!
//! Owns the active screen, shell route, first-paint slide wave, active slide
//! target, warning monitor, page heading, status line, and panel statics widget
//! tree with all fields private so pages and renderers borrow narrow chrome
//! state rather than `FrontendState`.

use crate::app::frontend::menu_page_render::PanelStatics;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_rules::RulesSource;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::menu_page::MenuPageSpec;
use crate::ui::shell::slide::{ShellFrameWave, SlideColumn};
use crate::ui::shell::static_reveal::{HEADING_KIND1, PresentedKind1Static, STATUS_LINE_KIND1};
use crate::ui::shell::warning_monitor::WarningMonitor;

/// Why an external network launch (docs/en/spawn.md) is at the main menu. It
/// shows the empty menu backdrop there and takes no shell input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalMenuWait {
    /// Admission, before the match first reaches the screen.
    Joining,
    /// The match ran; the launch is reporting it.
    Reporting,
}

/// Which shell dialog a first-paint slide belongs to. Every allow-listed shell
/// dialog slides on its own first paint; this identifies the one currently
/// showing so the trigger can detect entry edges and look up its slide column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSlideKind {
    MainMenu,
    SinglePlayer,
    MoviesAndCredits,
    MovieList,
    Replays,
    Mods,
    MixMods,
    GetMods,
    PlayProfiles,
    Skirmish,
    Campaign,
    LoadSavedGame,
    Options,
    WolWelcome,
    WolLogin,
    WolLobby,
    WolOptions,
    WolSoundOptions,
    WolAutoLoginQuery,
    WolLocale,
    WolMyInformation,
    WolBuddyList,
    WolQuickMatch,
    WolAddBuddyQuery,
    Keyboard,
    LanLobby,
    NetworkSetup(crate::ui::multiplayer_setup::SetupDialog),
    ChooseMap,
    Score,
    CampaignScore,
    CampaignEnd,
    RandomMap,
}

impl ShellSlideKind {
    /// The slide kind for a campaign score dialog variant.
    pub fn campaign_score(dialog: crate::ui::campaign_score_shell::CampaignScoreDialog) -> Self {
        match dialog {
            crate::ui::campaign_score_shell::CampaignScoreDialog::Victory => Self::CampaignScore,
            crate::ui::campaign_score_shell::CampaignScoreDialog::CampaignEnd => Self::CampaignEnd,
        }
    }

    /// Dialog resource id used to look up the slide column definition.
    pub fn dialog_id(self) -> DialogResourceId {
        DialogResourceId(match self {
            ShellSlideKind::MainMenu => 0x00E2,
            ShellSlideKind::SinglePlayer => 0x0100,
            ShellSlideKind::MoviesAndCredits => 0x0101,
            ShellSlideKind::MovieList => 0x0129,
            ShellSlideKind::Replays => crate::ui::replays_shell::DIALOG.0,
            ShellSlideKind::Mods => crate::ui::mods_shell::DIALOG.0,
            ShellSlideKind::MixMods => crate::ui::mix_mods_shell::DIALOG.0,
            ShellSlideKind::GetMods => crate::ui::get_mods_shell::DIALOG.0,
            ShellSlideKind::PlayProfiles => crate::ui::play_profiles_shell::DIALOG.0,
            ShellSlideKind::Skirmish => 0x0102,
            ShellSlideKind::Campaign => 0x0094,
            ShellSlideKind::LoadSavedGame => 0x00B7,
            ShellSlideKind::Options => 0x00D5,
            ShellSlideKind::WolWelcome => 0x010E,
            ShellSlideKind::WolLogin => 0x010F,
            ShellSlideKind::WolLobby => 0x0113,
            ShellSlideKind::WolOptions => 0x02BC,
            ShellSlideKind::WolSoundOptions => 0x00D6,
            ShellSlideKind::WolAutoLoginQuery => 0x0112,
            ShellSlideKind::WolLocale => 0x00FE,
            ShellSlideKind::WolMyInformation => 0x0114,
            ShellSlideKind::WolBuddyList => 0x0116,
            ShellSlideKind::WolQuickMatch => 0x0117,
            ShellSlideKind::WolAddBuddyQuery => 0x0122,
            ShellSlideKind::Keyboard => 0x00A3,
            ShellSlideKind::LanLobby => 0xBB,
            ShellSlideKind::NetworkSetup(dialog) => dialog.page().dialog.0,
            ShellSlideKind::ChooseMap => 0x006B,
            ShellSlideKind::Score => 0x0108,
            ShellSlideKind::CampaignScore => 0x0103,
            ShellSlideKind::CampaignEnd => 0x0BC7,
            ShellSlideKind::RandomMap => 0x0105,
        })
    }

    /// Slide column for this dialog with `rows` right-panel tile rows.
    pub fn column(self, rows: u32, page: Option<&MenuPageSpec>) -> SlideColumn {
        let spec = crate::ui::shell::slide::slide_spec_for(self.dialog_id())
            .expect("rendered shell dialog must have a slide column");
        let page = page.filter(|page| page.dialog == self.dialog_id());
        let top_buttons = page.map_or_else(
            || match self {
                ShellSlideKind::MainMenu => {
                    crate::ui::main_menu_shell::MAIN_MENU_PAGE.stacked.len() as u32
                }
                ShellSlideKind::Options => {
                    crate::ui::main_menu_dialogs::options::shell::OPTIONS_PAGE
                        .stacked
                        .len() as u32
                }
                ShellSlideKind::Skirmish => spec.top_buttons + 2,
                ShellSlideKind::LoadSavedGame => {
                    crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE
                        .stacked
                        .len() as u32
                }
                _ => spec.top_buttons,
            },
            |page| page.stacked.len() as u32,
        );
        let mut column = crate::ui::shell::slide::SlideDialogSpec {
            top_buttons,
            top_panel: spec.top_panel && page.is_none_or(crate::ui::wol_lobby::keeps_top_panel),
            ..spec
        }
        .column(rows);
        if self == Self::MainMenu {
            column.button_above_back = crate::ui::main_menu_shell::HAS_EDITION_SWITCH;
        }
        column
    }
}

/// Closed owner of active screen/route, shell slide state, and right-panel
/// statics (warning monitor, heading, status line, and their widget tree).
pub struct ShellChromeOwner {
    screen: GameScreen,
    shell_route: ShellRoute,
    first_paint_slide: Option<ShellFrameWave>,
    slide_active_shell: Option<ShellSlideKind>,
    monitor: WarningMonitor,
    page_title: PresentedKind1Static,
    status_line: PresentedKind1Static,
    panel_statics: PanelStatics,
}

impl ShellChromeOwner {
    pub fn new(screen: GameScreen, shell_route: ShellRoute) -> Self {
        Self {
            screen,
            shell_route,
            first_paint_slide: None,
            slide_active_shell: None,
            monitor: WarningMonitor::default(),
            page_title: PresentedKind1Static::new(HEADING_KIND1),
            status_line: PresentedKind1Static::new(STATUS_LINE_KIND1),
            panel_statics: PanelStatics::default(),
        }
    }

    pub fn screen(&self) -> &GameScreen {
        &self.screen
    }

    pub fn screen_mut(&mut self) -> &mut GameScreen {
        &mut self.screen
    }

    pub fn set_screen(&mut self, screen: GameScreen) {
        if std::mem::discriminant(&self.screen) != std::mem::discriminant(&screen) {
            let label = match &screen {
                GameScreen::MainMenu => "screen/main_menu",
                GameScreen::Loading => "screen/loading",
                GameScreen::InGame => "screen/in_game",
                GameScreen::MissionResult { .. } => "screen/mission_result",
            };
            crate::util::crash::breadcrumb(label, 0);
        }
        self.screen = screen;
    }

    pub fn shell_route(&self) -> ShellRoute {
        self.shell_route
    }

    pub fn set_shell_route(&mut self, route: ShellRoute) {
        self.shell_route = route;
    }

    pub fn rules_source(&self) -> RulesSource {
        RulesSource::of(self.shell_route, &self.screen)
    }

    pub fn first_paint_slide(&self) -> Option<&ShellFrameWave> {
        self.first_paint_slide.as_ref()
    }

    pub fn first_paint_slide_mut(&mut self) -> Option<&mut ShellFrameWave> {
        self.first_paint_slide.as_mut()
    }

    pub fn set_first_paint_slide(&mut self, wave: Option<ShellFrameWave>) {
        self.first_paint_slide = wave;
    }

    pub fn slide_active_shell(&self) -> Option<ShellSlideKind> {
        self.slide_active_shell
    }

    pub fn set_slide_active_shell(&mut self, kind: Option<ShellSlideKind>) {
        self.slide_active_shell = kind;
    }

    pub fn monitor(&self) -> &WarningMonitor {
        &self.monitor
    }

    pub fn monitor_mut(&mut self) -> &mut WarningMonitor {
        &mut self.monitor
    }

    pub fn reset_monitor(&mut self) {
        self.monitor = WarningMonitor::default();
    }

    pub fn page_title(&self) -> &PresentedKind1Static {
        &self.page_title
    }

    pub fn page_title_mut(&mut self) -> &mut PresentedKind1Static {
        &mut self.page_title
    }

    pub fn status_line(&self) -> &PresentedKind1Static {
        &self.status_line
    }

    pub fn status_line_mut(&mut self) -> &mut PresentedKind1Static {
        &mut self.status_line
    }

    pub fn panel_statics_mut(&mut self) -> &mut PanelStatics {
        &mut self.panel_statics
    }

    pub fn reset_dialog_statics(&mut self) {
        self.monitor = WarningMonitor::default();
        self.page_title.reset();
        self.status_line.reset();
    }

    pub fn invalidate_dialog_instance(&mut self) {
        self.slide_active_shell = None;
        self.first_paint_slide = None;
    }
}

/// Forget the destroyed/recreated 0xE2 dialog instance at an actual route
/// boundary, even when the destination never reaches a paint, so a collapsed
/// 0xE2 -> 0x100 -> Back round trip makes a fresh 0xE2 entry edge (new
/// statics, new slide) instead of inheriting the old terminal title.
pub fn invalidate_main_menu_dialog_instance(
    chrome: &mut ShellChromeOwner,
    dialogs: &mut crate::ui::shell::controller::DialogController,
) {
    chrome.invalidate_dialog_instance();
    dialogs.restart_instance(crate::ui::main_menu_shell::MAIN_MENU_DIALOG);
}
