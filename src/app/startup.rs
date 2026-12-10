//! What the process shows as it starts and when it cannot go on: the
//! retail splash and the first-run intro after it, the status card with its
//! import dialog and the files it names.

use crate::app::frontend::startup_splash::StartupSplashPresentation;
use crate::app::frontend::status_screen::CardUi;
use crate::app::initialize::StartupFiles;
use crate::ui::asset_import::AssetImport;
use crate::util::time::Instant;

/// The process's start-up presentation and the status card.
pub(crate) struct Startup {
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
    /// A folder the startup-failure card's Open Folder could not show: the
    /// card says where it is instead.
    unopened_folder: Option<std::path::PathBuf>,
}

impl Startup {
    pub(crate) fn new(files: StartupFiles, splash: Option<StartupSplashPresentation>) -> Self {
        Self {
            files,
            splash,
            intro_pending: false,
            status_drawn: false,
            status_card: CardUi::default(),
            asset_import: AssetImport::default(),
            unopened_folder: None,
        }
    }

    /// The config and settings files the error screen names.
    pub(crate) fn files(&self) -> &StartupFiles {
        &self.files
    }

    /// The splash, while it still holds the display at `now`.
    pub(crate) fn active_splash(&self, now: Instant) -> Option<&StartupSplashPresentation> {
        self.splash.as_ref().filter(|splash| splash.is_active(now))
    }

    /// The splash has not ended yet, held or waiting behind the logo movie.
    pub(crate) fn shows_splash(&self) -> bool {
        self.splash.is_some()
    }

    /// The active splash reached the screen at `now`; its hold counts from
    /// here.
    pub(crate) fn mark_splash_presented(&mut self, now: Instant) {
        self.splash
            .as_mut()
            .expect("active startup splash exists")
            .mark_presented(now);
    }

    /// The splash hold is over.
    pub(crate) fn end_splash(&mut self) {
        self.splash = None;
    }

    /// Whether the first-run intro plays once the splash ends (`[Intro]
    /// Play=`).
    pub(crate) fn queue_intro(&mut self, play: bool) {
        self.intro_pending = play;
    }

    /// The first-run intro is due: true once, after it was queued.
    pub(crate) fn take_intro(&mut self) -> bool {
        std::mem::take(&mut self.intro_pending)
    }

    /// A status card was drawn this frame.
    pub(crate) fn mark_status_drawn(&mut self) {
        self.status_drawn = true;
    }

    /// Whether a status card was drawn since the last take.
    pub(crate) fn take_status_drawn(&mut self) -> bool {
        std::mem::take(&mut self.status_drawn)
    }

    pub(crate) fn status_card_mut(&mut self) -> &mut CardUi {
        &mut self.status_card
    }

    pub(crate) fn asset_import(&self) -> &AssetImport {
        &self.asset_import
    }

    /// The import dialog, for the status card that steps it.
    pub(crate) fn asset_import_mut(&mut self) -> &mut AssetImport {
        &mut self.asset_import
    }

    /// The folder Open Folder could not show, for the card to name.
    pub(crate) fn unopened_folder(&self) -> Option<&std::path::Path> {
        self.unopened_folder.as_deref()
    }

    /// Open Folder could not show `folder`: a button that only writes to the
    /// log looks broken.
    pub(crate) fn set_unopened_folder(&mut self, folder: std::path::PathBuf) {
        self.unopened_folder = Some(folder);
    }
}
