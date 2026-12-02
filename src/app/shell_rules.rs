//! The shell's own rules, with one owner, and the one rule for which rules
//! answer: on the main menu's network pages the shell's, otherwise the
//! installed world's, else the shell's ([`active_rules`]). Startup loads the
//! shell's rules with the archives (`app::initialize`), a network room
//! projects the process Countries into them
//! (`App::prepare_multiplayer_settings`), and a world install keeps its
//! overlay types for the random-map preview
//! (`loading::transitions::install_world_presentation`). Entry points
//! resolve the active rules where they lend the owners and hand the answer
//! down; a step that holds the match for writing takes the [`RulesSource`]
//! and resolves at its read, after its own writes. A step that changes the
//! shell's page before it reads rules builds the source after the change.

use std::sync::Arc;

use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;
use crate::app::shell_route::ShellRoute;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::skirmish_colors::SkirmishColorMode;
use crate::ui::game_screen::GameScreen;

/// The rules the shell's pages read while no world answers for them, and
/// the overlay types the last world loaded.
pub(crate) struct ShellRules {
    /// Game data from rules.ini: the startup-shell rules loaded at boot for
    /// menu presentation; match paths read the runtime-bound copy
    /// ([`active_rules`]).
    rules: Option<RuleSet>,
    /// Shell-retained overlay registry for the random-map preview: keeps the
    /// last-loaded match registry across scenario exit, matching the pre-F07
    /// persistence of the old app field. Match paths read the runtime-bound
    /// copy ([`active_overlays`]).
    preview_overlays: Option<Arc<OverlayTypeRegistry>>,
}

impl ShellRules {
    /// The rules startup loaded, if it did; no overlay types until a world
    /// loads.
    pub(crate) fn new(startup: Option<RuleSet>) -> Self {
        Self {
            rules: startup,
            preview_overlays: None,
        }
    }

    /// The shell's rules, whatever world is installed.
    pub(crate) fn rules(&self) -> Option<&RuleSet> {
        self.rules.as_ref()
    }

    /// Project the process registry's multiplayer Countries into the shell's
    /// rules (`ProcessAssets::project_multiplayer_countries`), as a network
    /// room's setup starts from them.
    pub(crate) fn project_network_countries(&mut self, process_assets: &ProcessAssets) {
        if let Some(rules) = self.rules.as_mut() {
            process_assets.project_multiplayer_countries(rules);
        }
    }

    /// Keep the overlay types an installed world loaded, for the random-map
    /// preview after the world goes.
    pub(crate) fn retain_preview_overlays(&mut self, registry: Option<Arc<OverlayTypeRegistry>>) {
        self.preview_overlays = registry;
    }
}

/// Where the active rules come from, by the page shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RulesSource {
    /// The shell's rules, even while a finished world is retained.
    Shell,
    /// The installed world's rules (the published copy while lent,
    /// `SimHost::runtime`), else the shell's.
    MatchThenShell,
}

impl RulesSource {
    /// The source for `route` on `screen`: the shell's on the main menu's
    /// network pages (WOL, a WOL or LAN lobby, network setup), the world's
    /// otherwise.
    pub(crate) fn of(route: ShellRoute, screen: &GameScreen) -> Self {
        if *screen == GameScreen::MainMenu
            && (matches!(route, ShellRoute::Wol | ShellRoute::WolLobby)
                || route == ShellRoute::LanLobby
                || route == ShellRoute::NetworkSetup)
        {
            // Network choices must agree before loading. Keep the old world's
            // Rules with its objects, but don't offer its map's colors or Types
            // in the next room. PrepareSession refreshed startup's Countries.
            Self::Shell
        } else {
            Self::MatchThenShell
        }
    }
}

/// The active rules: runtime-bound during a match, startup-shell rules
/// otherwise, and the shell's on the network pages ([`RulesSource::of`]).
pub(crate) fn active_rules<'a>(
    source: RulesSource,
    shell: &'a ShellRules,
    sim: &'a SimHost,
) -> Option<&'a RuleSet> {
    match source {
        RulesSource::Shell => shell.rules(),
        RulesSource::MatchThenShell => sim
            .runtime()
            .map(|rt| &rt.resources.rules)
            .or(shell.rules()),
    }
}

/// The overlay registry: runtime-bound during a match, shell-retained
/// (last loaded) otherwise — exactly the old field's lifecycle.
pub(crate) fn active_overlays<'a>(
    shell: &'a ShellRules,
    sim: &'a SimHost,
) -> Option<&'a OverlayTypeRegistry> {
    sim.runtime()
        .map(|rt| rt.resources.rules.overlay_registry())
        .or(shell.preview_overlays.as_deref())
}

/// The colours a lobby lists under `rules`; YR's eight before any rules
/// load.
pub(crate) fn lobby_colors(rules: Option<&RuleSet>) -> SkirmishColorMode {
    rules.map(RuleSet::skirmish_colors).unwrap_or_default()
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::{runtime::SimRuntime, world::Simulation};
    use std::ptr;

    /// On the main menu's network pages the shell's rules answer while a
    /// finished world is still installed; elsewhere the world's, and the
    /// shell's once no world is.
    #[test]
    fn active_rules_answers_shell_rules_on_network_pages_beside_a_retained_world() {
        let shell = ShellRules::new(Some(
            RuleSet::from_ini(&IniFile::from_str("")).expect("empty rules"),
        ));
        let shell_rules = shell.rules().expect("shell rules");
        let answer = |route: ShellRoute, screen: GameScreen, host: &SimHost| -> *const RuleSet {
            active_rules(RulesSource::of(route, &screen), &shell, host).expect("rules answer")
        };
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let world_rules = &host.runtime().expect("installed world").resources.rules;
        assert!(!ptr::eq(world_rules, shell_rules));
        let lan_lobby = answer(ShellRoute::LanLobby, GameScreen::MainMenu, &host);
        assert!(ptr::eq(lan_lobby, shell_rules));
        let skirmish = answer(ShellRoute::Skirmish, GameScreen::MainMenu, &host);
        assert!(ptr::eq(skirmish, world_rules));
        let in_game = answer(ShellRoute::NetworkSetup, GameScreen::InGame, &host);
        assert!(ptr::eq(in_game, world_rules));
        let empty = answer(
            ShellRoute::Skirmish,
            GameScreen::MainMenu,
            &SimHost::default(),
        );
        assert!(ptr::eq(empty, shell_rules));
    }
}
