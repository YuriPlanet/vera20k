//! Frontend shell route: one enum owns which shell surface is active on the
//! `MainMenu` screen.
//!
//! A terminal menu error is owned separately by the frontend; it stops shell
//! rendering and input without creating an alternate gameplay route.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellRoute {
    /// The stock main menu (or its degraded fallback).
    #[default]
    MainMenu,
    /// The single-player shell page.
    SinglePlayer,
    /// Movies & Credits page `0x101`.
    MoviesAndCredits,
    /// Movie list `0x129`, reached from Movies & Credits.
    MovieList,
    /// Recent skirmish and multiplayer replay files.
    Replays,
    /// VERA's Mods page (`ui::mods_shell`), reached from the main menu.
    Mods,
    /// VERA's Mix Mods page (`ui::mix_mods_shell`), reached from Mods.
    MixMods,
    /// VERA's Get Mods page (`ui::get_mods_shell`), reached from Mods.
    GetMods,
    /// VERA's Play Profiles page (`ui::play_profiles_shell`), reached from Options → Profiles.
    PlayProfiles,
    /// Campaign selection `0x94`, reached from Single Player.
    Campaign,
    /// Load Saved Game `0xB7`, reached from Single Player.
    LoadSavedGame,
    /// Westwood Online before the lobby, reached from Internet: welcome
    /// `0x10E`, login `0x10F`, the wait box `0xC4` and the boxes
    /// `0xD0`/`0x126` over the empty backdrop.
    Wol,
    /// The Westwood Online custom-match lobby `0x113`.
    WolLobby,
    /// LAN discovery BB.
    LanLobby,
    /// LAN host BC or guest BD; MatchSession owns the host role.
    NetworkSetup,
    /// The native skirmish shell `0x102`. It is entered only from the
    /// single-player shell (directly, or on resume after a match), so Back
    /// returns there.
    Skirmish,
}

/// A page drawn over the current screen, top first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalPage {
    /// The main-menu shell error card.
    ShellError,
    NetworkFailure,
    /// 0xEA, the in-game connection wait.
    NetworkWait,
    /// A3, from the launcher or in-game Options.
    Keyboard,
    /// A shell message box over a page other than the main menu.
    ShellMessageBox,
}

/// The page that owns the current screen when no modal page is open.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ScreenPage {
    FullscreenMovie,
    CreditsRoll,
    MovieList,
    Replays,
    /// VERA's Mods page.
    Mods,
    /// VERA's Mix Mods page.
    MixMods,
    /// VERA's Get Mods page.
    GetMods,
    /// VERA's Play Profiles page.
    PlayProfiles,
    Campaign,
    LanLobby,
    NetworkSetup,
    Wol,
    LoadSavedGame,
    /// Launcher Options 0xD5, over the main menu.
    LauncherOptions,
    Skirmish,
    SinglePlayer,
    MoviesAndCredits,
    /// The main menu 0xE2, also for a route whose page is not built.
    #[default]
    MainMenu,
    Loading,
    /// An in-scenario modal drawn as its active-game shell.
    InGameShell(crate::ui::pause_menu::InGameMenuState),
    /// An in-scenario modal without its retail art.
    InGameCard,
    /// The battlefield, under any popup it keeps drawing (0xCF, Surrender).
    Battlefield,
    CoopScore,
    CampaignScore,
    Score,
    /// A result with no native score page.
    ResultCard,
}

/// The layer that takes a window input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputLayer {
    /// Takes every event; a release still drops held input state.
    HouseOutcomeWait,
    /// A shell slide or the quit cascade: no page takes input.
    ShellTransition,
    Page(ModalPage),
    Screen(ScreenPage),
}
