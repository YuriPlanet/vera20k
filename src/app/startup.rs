//! What the process shows as it starts and when it cannot go on: the
//! retail splash and the first-run intro after it, the status card with its
//! import dialog and the files it names.

use vera20k_gui::{DialogId, DialogKind, Gui, InputEvent, NodeKind, Prop, UiEvent, Value};

use crate::app::frontend::startup_splash::StartupSplashPresentation;
use crate::ui::asset_import::AssetImport;
use crate::ui::shell::geom::RectPx;
use crate::util::folder_picker::Pick;
use crate::util::time::Instant;

/// What the startup error card says about the player's own files.
#[derive(Debug, Default)]
pub struct StartupFiles {
    /// The VERA.INI this launch read, or where a new one belongs.
    pub config_file: Option<std::path::PathBuf>,
    /// Why the launch has no game configuration, when it has none.
    pub problem: Option<StartupProblem>,
    /// The own game folder of a launch from the app bundle or the AppImage
    /// (`app_bundle::own_game_folder`), when the game folder it uses lacks
    /// the game or is in the own game folder.
    pub own_game_folder: Option<std::path::PathBuf>,
}

impl StartupFiles {
    /// Where the error card asks the player to copy the game, offering to
    /// open the folder and start again: the own game folder, unless the
    /// player's own files stopped the launch first.
    pub fn copy_game_to(&self) -> Option<&std::path::Path> {
        match self.problem {
            None => self.own_game_folder.as_deref(),
            Some(_) => None,
        }
    }
}

/// Which of the player's own files stopped startup, so the error card does
/// not send them looking for game files that are fine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupProblem {
    /// VERA.INI could not be read or parsed.
    ConfigFile,
    /// The settings folder or VERA.INI could not be prepared;
    /// the folder, when it is known.
    Settings(Option<std::path::PathBuf>),
}

impl StartupProblem {
    /// Where a failed `GameConfig::load` stopped: the file itself, or the
    /// settings folder it names or defaults to.
    pub fn of_config_load(error: &anyhow::Error) -> Self {
        if error
            .downcast_ref::<crate::util::config::ConfigFileError>()
            .is_some()
        {
            Self::ConfigFile
        } else {
            Self::Settings(None)
        }
    }
}

/// An action button shown on an asset-independent status card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Quit,
    BackToMenu,
    WatchReplay,
    Resume,
    Abort,
    Leave,
    /// Open the import dialog on the startup-failure card.
    ImportAssets,
    /// Ask the platform for the retail installation's folder, or a ZIP of it.
    Choose(Pick),
    /// Leave the import dialog.
    CancelImport,
    /// Let the player choose the game folder again and restart once the
    /// chosen folder holds the retail master archives.
    ChangeGameFolder,
    /// Start again, which looks for the game anew (`app_bundle`).
    TryAgain,
}

impl Action {
    /// Escape's button: the one that backs out of the card.
    pub fn cancels(self) -> bool {
        matches!(
            self,
            Self::Resume | Self::Quit | Self::BackToMenu | Self::CancelImport
        )
    }
}

/// The card's buttons as gui nodes, in click order: the gui runs hover, press
/// capture and Enter (the first button) / Escape (the first that backs out);
/// the card only paints them.
pub struct CardUi {
    gui: Gui,
    dialog: Option<DialogId>,
    /// The actions and rects the nodes were built from.
    built: Vec<(Action, RectPx)>,
    /// The window-pixel pointer the gui last saw.
    pointer: Option<(i32, i32)>,
}

impl Default for CardUi {
    fn default() -> Self {
        Self {
            gui: Gui::new(4),
            dialog: None,
            built: Vec::new(),
            pointer: None,
        }
    }
}

impl CardUi {
    /// Rebuilds the nodes when the card's buttons or size changed, and moves
    /// the gui's pointer to `cursor`: a card that appears under a still
    /// pointer shows its hover at once.
    pub fn sync_rects(&mut self, wanted: Vec<(Action, RectPx)>, cursor: (i32, i32)) {
        if self.dialog.is_none() || wanted != self.built {
            if let Some(dialog) = self.dialog.take() {
                let _ = self.gui.pop_dialog(dialog);
            }
            self.dialog = self.build(&wanted);
            self.built = wanted;
            self.pointer = None;
        }
        if self.pointer != Some(cursor) {
            self.pointer = Some(cursor);
            let (x, y) = cursor;
            self.gui.input(InputEvent::PointerMove { x, y }, 0);
        }
    }

    fn build(&mut self, buttons: &[(Action, RectPx)]) -> Option<DialogId> {
        let root = self.gui.create(NodeKind::Dialog, None).ok()?;
        let mut nodes = Vec::new();
        for (_, rect) in buttons {
            let node = self.gui.create(NodeKind::Button, Some(root)).ok()?;
            let _ = self.gui.set(node, Prop::Rect, Value::Rect(*rect));
            // The card acts on a left release over a button alone: a press
            // dragged onto it, or one held since before the card showed.
            let _ = self
                .gui
                .set(node, Prop::ReleaseActivates, Value::Bool(true));
            nodes.push(node);
        }
        let cancel = buttons
            .iter()
            .zip(&nodes)
            .find(|((action, _), _)| action.cancels())
            .map(|(_, node)| *node);
        for (node, prop) in [
            (nodes.first().copied(), Prop::Default),
            (cancel, Prop::Cancel),
        ] {
            let _ = node.map(|n| self.gui.set(n, prop, Value::Bool(true)));
        }
        self.gui.push_dialog(root, DialogKind::Page).ok()
    }

    fn index_of(&self, node: vera20k_gui::NodeId) -> Option<usize> {
        let root = self.gui.dialog_root(self.dialog?)?;
        self.gui
            .tree()
            .children(root)
            .ok()?
            .iter()
            .position(|n| *n == node)
    }

    /// The button under the pointer, by click order.
    pub fn hovered(&self) -> Option<usize> {
        self.index_of(self.gui.hovered()?)
    }

    /// Feeds one input; the actions its buttons activated.
    pub fn input(&mut self, event: InputEvent) -> Vec<Action> {
        self.gui.input(event, 0);
        self.gui
            .drain_events()
            .into_iter()
            .filter_map(|event| match event {
                UiEvent::Activated { node } => self.index_of(node),
                _ => None,
            })
            .filter_map(|index| self.built.get(index).map(|(action, _)| *action))
            .collect()
    }
}

/// The process's start-up presentation and the status card.
pub struct Startup {
    /// The config and settings files the error screen names (`initialize`).
    files: StartupFiles,
    /// Retail process-start splash, held until its post-present deadline.
    splash: Option<StartupSplashPresentation>,
    /// WinMain's `[Intro] Play=` bit (`[0xA8E960] & 4`), consumed at launch:
    /// the first-run intro starts once the splash hold ends (`0x0052CA65`).
    intro_pending: bool,
    /// Set by each status-screen draw and taken by the frame's cursor owner:
    /// the card has no retail art, so the window's own cursor shows over it.
    status_drawn: bool,
    /// The utility card's buttons as gui nodes: hover, press and the
    /// Enter/Escape keys run there (`status_screen::CardUi`).
    status_card: CardUi,
    /// The "import game files" dialog on the startup-failure card: what step it
    /// is on, and therefore which buttons the card shows.
    asset_import: AssetImport,
    /// Why choosing the game folder again did not save or restart: the card
    /// says so instead of closing or looking unchanged.
    game_folder_error: Option<String>,
}

impl Startup {
    pub fn new(files: StartupFiles, splash: Option<StartupSplashPresentation>) -> Self {
        Self {
            files,
            splash,
            intro_pending: false,
            status_drawn: false,
            status_card: CardUi::default(),
            asset_import: AssetImport::default(),
            game_folder_error: None,
        }
    }

    /// The config and settings files the error screen names.
    pub fn files(&self) -> &StartupFiles {
        &self.files
    }

    /// The splash, while it still holds the display at `now`.
    pub fn active_splash(&self, now: Instant) -> Option<&StartupSplashPresentation> {
        self.splash.as_ref().filter(|splash| splash.is_active(now))
    }

    /// The splash has not ended yet, held or waiting behind the logo movie.
    pub fn shows_splash(&self) -> bool {
        self.splash.is_some()
    }

    /// The splash reached the screen, so its minimum hold is counting down.
    pub fn splash_hold_armed(&self) -> bool {
        self.splash
            .as_ref()
            .is_some_and(|splash| splash.hold_armed())
    }

    /// Shell work deferred past startup can run: the startup logo has ended
    /// and, when a splash exists, it has reached the screen and its hold is
    /// counting. This does not wait for a logo that failed to play; the
    /// splash present alone is enough to cover the work, and without a splash
    /// the menu must not draw before it.
    pub fn deferred_shell_ready(&self, movie_playing: bool) -> bool {
        deferred_shell_ready(movie_playing, self.shows_splash(), self.splash_hold_armed())
    }

    /// The active splash reached the screen at `now`; its hold counts from
    /// here.
    pub fn mark_splash_presented(&mut self, now: Instant) {
        self.splash
            .as_mut()
            .expect("active startup splash exists")
            .mark_presented(now);
    }

    /// The splash hold is over.
    pub fn end_splash(&mut self) {
        self.splash = None;
    }

    /// Whether the first-run intro plays once the splash ends (`[Intro]
    /// Play=`).
    pub fn queue_intro(&mut self, play: bool) {
        self.intro_pending = play;
    }

    /// The first-run intro is due: true once, after it was queued.
    pub fn take_intro(&mut self) -> bool {
        std::mem::take(&mut self.intro_pending)
    }

    /// A status card was drawn this frame.
    pub fn mark_status_drawn(&mut self) {
        self.status_drawn = true;
    }

    /// Whether a status card was drawn since the last take.
    pub fn take_status_drawn(&mut self) -> bool {
        std::mem::take(&mut self.status_drawn)
    }

    pub fn status_card_mut(&mut self) -> &mut CardUi {
        &mut self.status_card
    }

    pub fn asset_import(&self) -> &AssetImport {
        &self.asset_import
    }

    /// The import dialog, for the status card that steps it.
    pub fn asset_import_mut(&mut self) -> &mut AssetImport {
        &mut self.asset_import
    }

    /// Why choosing the game folder again did not finish, for the card to name.
    pub fn game_folder_error(&self) -> Option<&str> {
        self.game_folder_error.as_deref()
    }

    pub fn set_game_folder_error(&mut self, error: String) {
        self.game_folder_error = Some(error);
    }

    pub fn clear_game_folder_error(&mut self) {
        self.game_folder_error = None;
    }
}

/// Validate `game` as a Yuri's Revenge folder and save it as the launch's
/// `[Paths] GameDir` in `settings_dir`.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub fn save_chosen_game_folder(
    settings_dir: &std::path::Path,
    game: &std::path::Path,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        crate::assets::asset_manager::holds_master_archives(game),
        "the folder has no ra2md.mix and ra2.mix: {}",
        game.display()
    );
    crate::util::config::select_game_folder(settings_dir, game)
}

/// Whether shell work deferred past startup can run: the startup logo has
/// ended and, when a splash exists, it has reached the screen and its hold is
/// counting.
fn deferred_shell_ready(movie_playing: bool, shows_splash: bool, splash_hold_armed: bool) -> bool {
    !movie_playing && (!shows_splash || splash_hold_armed)
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::deferred_shell_ready;
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    use super::save_chosen_game_folder;

    #[test]
    fn deferred_shell_waits_for_the_logo_and_an_armed_splash() {
        assert!(!deferred_shell_ready(true, true, true));
        assert!(!deferred_shell_ready(false, true, false));
        assert!(deferred_shell_ready(false, true, true));
        assert!(deferred_shell_ready(false, false, false));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[test]
    fn choosing_a_game_folder_requires_the_masters_and_updates_veraini() {
        let root = std::env::temp_dir().join(format!("vera20k-choose-game-{}", std::process::id()));
        let settings = root.join("settings");
        let game = root.join("game");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(
            settings.join("VERA.INI"),
            b"[Paths]\nGameDir=old\n[VERA]\nPlayerName=Tester\n",
        )
        .unwrap();
        assert!(save_chosen_game_folder(&settings, &game).is_err());
        assert!(
            std::fs::read_to_string(settings.join("VERA.INI"))
                .unwrap()
                .contains("GameDir=old")
        );
        std::fs::write(game.join("ra2.mix"), b"").unwrap();
        std::fs::write(game.join("RA2MD.MIX"), b"").unwrap();
        save_chosen_game_folder(&settings, &game).unwrap();
        let saved = std::fs::read_to_string(settings.join("VERA.INI")).unwrap();
        assert!(
            saved.contains(&format!("GameDir={}", game.display())),
            "{saved}"
        );
        assert!(saved.contains("PlayerName=Tester"), "{saved}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
