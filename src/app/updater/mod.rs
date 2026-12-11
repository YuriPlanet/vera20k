//! The desktop updater.
//!
//! A game built by the Release workflow (`VERA20K_COMMIT`) and started from
//! its release package checks `latest.json` on a worker thread from the end
//! of startup ([`launch`]). A newer release whose manifest verifies against
//! the update key is offered before the main menu first shows, which waits
//! for the check up to [`MENU_HOLD`], or else once the main menu is idle, in
//! the shell's own message boxes: Update, Skip This Version or Later, beside
//! what changed (`notes`). Update downloads it with
//! progress in the box, checks its size and SHA-256, installs it and restarts
//! into it. A release this program cannot install, after an updater or key
//! change, is offered the same way as a download by hand: from vera20k.org,
//! or after a key change from the GitHub releases (`manifest::Offer`).
//! Nothing is asked during a match, and a check that fails, offline
//! included, stays silent. Vera Options' Check for Updates checks when the
//! player asks, offers a skipped version too, and says what it found, a
//! failure included. When the online lobby says this version is behind, the
//! game checks again and offers a newer release at the next idle main menu,
//! a skipped version too ([`lobby_outdated`]).
//! Publication: `.github/release/downloads.md`.

mod fetch;
mod install;
mod manifest;
pub mod notes;

use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::{MainMenuOwner, ShellMessageBoxPurpose};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::web_link::{DOWNLOAD_PAGE, open_in_browser};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::modal::ShellBox;
use crate::util::time::{Duration, Instant};

use fetch::Progress;
use install::Package;
use manifest::{Offer, Release, Version};

/// How often a pending check or download is polled.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// How long the main menu's first entry waits for the startup check over the
/// empty backdrop ([`Updater::holds_main_menu`]).
const MENU_HOLD: Duration = Duration::from_secs(2);

/// Set only for the Release workflow's update test (`tools/update_test.py`).
const UNATTENDED: bool = option_env!("VERA20K_UPDATE_UNATTENDED").is_some();

/// Where [`Offer::NewKey`] sends the player.
const GITHUB_RELEASES: &str = "https://github.com/YuriPlanet/vera20k/releases";

/// Host effect requested by [`poll`].
#[derive(Clone, Copy)]
pub enum UpdateEffect {
    /// Slide the main menu out and call [`open_offer`].
    LeaveMainMenuForOffer,
    /// Run the graceful quit cascade so the spawned updater helper restarts the app.
    ConfirmQuit,
}

/// Output of one updater poll tick.
pub struct UpdatePoll {
    pub next: Option<Instant>,
    pub effect: Option<UpdateEffect>,
}

/// The updater's single owner of its progress through one run of the game.
#[derive(Default)]
pub struct Updater {
    phase: Phase,
    /// The online lobby said this version is behind ([`lobby_outdated`]): a
    /// newer release waits for the idle main menu even when it was skipped.
    lobby_outdated: bool,
}

impl Updater {
    fn begin(&mut self, mut phase: Phase, now: Instant) {
        if let Phase::Checking { menu_hold, .. } = &mut phase {
            *menu_hold = Some(now + MENU_HOLD);
        }
        self.phase = phase;
    }

    pub fn holds_main_menu(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking {
                menu_hold: Some(_),
                ..
            }
        )
    }

    fn wait_for_check(&mut self, now: Instant) -> Instant {
        let next = now + POLL_INTERVAL;
        if let Phase::Checking { menu_hold, .. } = &mut self.phase {
            match *menu_hold {
                Some(until) if now < until => return next.min(until),
                _ => *menu_hold = None,
            }
        }
        next
    }

    /// Whether a newer release has been found and is waiting for the main menu
    /// to become idle before opening its offer dialog.
    pub fn has_pending_offer(&self) -> bool {
        matches!(self.phase, Phase::Found { .. })
    }

    fn lobby_outdated(&mut self, check: impl FnOnce() -> Result<Phase, &'static str>) {
        self.lobby_outdated = true;
        if matches!(self.phase, Phase::Finished)
            && let Ok(phase) = check()
        {
            log::info!("Updater: the lobby says this version is behind; checking again");
            self.phase = phase;
        }
    }

    fn found(&mut self, package: Package, offer: Offer, skipped: Option<Version>) {
        self.phase = if skipped == Some(offer.version()) && !self.lobby_outdated {
            log::info!("Updater: VERA20k {} was skipped", offer.version());
            Phase::Finished
        } else {
            Phase::Found { package, offer }
        };
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    NotStarted,
    Checking {
        package: Package,
        result: Receiver<anyhow::Result<Option<Offer>>>,
        asked: bool,
        menu_hold: Option<Instant>,
    },
    Found {
        package: Package,
        offer: Offer,
    },
    Offered {
        package: Package,
        offer: Offer,
    },
    Downloading {
        release: Release,
        progress: Arc<Progress>,
        result: Receiver<anyhow::Result<Command>>,
    },
    Finished,
}

/// Start the run's check as startup ends, before the shell's first frame.
pub fn launch(updater: &mut Updater, external_launch: bool) {
    let phase = if external_launch {
        Phase::Finished
    } else {
        start(false).unwrap_or(Phase::Finished)
    };
    updater.begin(phase, Instant::now());
}

/// Advance the updater; returns the next poll deadline and any host effect to
/// apply.
pub fn poll(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    updater: &mut Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    main_menu_ready: bool,
) -> UpdatePoll {
    let held = updater.holds_main_menu();
    let out = advance(
        platform,
        renderer,
        shell_art,
        chrome,
        main_menu,
        updater,
        dialogs,
        process_assets,
        strings,
        settings,
        main_menu_ready,
    );
    if held && !updater.holds_main_menu() {
        platform.window.request_redraw();
    }
    out
}

fn advance(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    updater: &mut Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    main_menu_ready: bool,
) -> UpdatePoll {
    let none = UpdatePoll {
        next: None,
        effect: None,
    };
    match std::mem::take(&mut updater.phase) {
        Phase::Checking {
            package,
            result,
            asked,
            menu_hold,
        } => match result.try_recv() {
            Ok(Ok(Some(offer))) => {
                let what = match offer {
                    Offer::Update(_) => "is available",
                    Offer::Manual { .. } => "needs a download by hand",
                    Offer::NewKey { .. } => "is signed by another key",
                };
                log::info!("Updater: VERA20k {} {what}", offer.version());
                if asked {
                    updater.phase = Phase::Offered { package, offer };
                    if main_menu.shell_message_box().is_some() {
                        crate::app::shell_main_menu::close_shell_message_box_from_controller(
                            main_menu, dialogs,
                        );
                    }
                    open_offer(
                        &platform.window,
                        renderer,
                        shell_art,
                        chrome,
                        main_menu,
                        updater,
                        dialogs,
                        process_assets,
                        settings,
                    );
                    return none;
                }
                let skipped = Version::parse(settings.skipped_update());
                updater.found(package, offer, skipped);
                advance(
                    platform,
                    renderer,
                    shell_art,
                    chrome,
                    main_menu,
                    updater,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    main_menu_ready,
                )
            }
            Ok(Ok(None)) => {
                log::info!("Updater: no newer release");
                updater.phase = Phase::Finished;
                if asked {
                    let text =
                        crate::i18n::tr_fill("VERA:UpToDate", &[("version", &Version::current())]);
                    show_notice(
                        &platform.window,
                        renderer,
                        shell_art,
                        main_menu,
                        dialogs,
                        process_assets,
                        strings,
                        settings,
                        text,
                    );
                }
                none
            }
            Ok(Err(error)) => {
                log::info!("Updater: check failed: {error:#}");
                updater.phase = Phase::Finished;
                if asked {
                    show_notice(
                        &platform.window,
                        renderer,
                        shell_art,
                        main_menu,
                        dialogs,
                        process_assets,
                        strings,
                        settings,
                        crate::i18n::tr(CHECK_FAILED),
                    );
                }
                none
            }
            Err(TryRecvError::Empty) => {
                updater.phase = Phase::Checking {
                    package,
                    result,
                    asked,
                    menu_hold,
                };
                UpdatePoll {
                    next: Some(updater.wait_for_check(Instant::now())),
                    effect: None,
                }
            }
            Err(TryRecvError::Disconnected) => {
                updater.phase = Phase::Finished;
                if asked {
                    show_notice(
                        &platform.window,
                        renderer,
                        shell_art,
                        main_menu,
                        dialogs,
                        process_assets,
                        strings,
                        settings,
                        crate::i18n::tr(CHECK_FAILED),
                    );
                }
                none
            }
        },
        Phase::Found {
            package,
            offer: Offer::Update(release),
        } if UNATTENDED => {
            download(
                &platform.window,
                renderer,
                shell_art,
                main_menu,
                updater,
                dialogs,
                process_assets,
                strings,
                settings,
                package,
                release,
            );
            UpdatePoll {
                next: Some(Instant::now() + POLL_INTERVAL),
                effect: None,
            }
        }
        Phase::Found { package, offer } => {
            if main_menu_ready {
                updater.phase = Phase::Offered { package, offer };
                UpdatePoll {
                    next: None,
                    effect: Some(UpdateEffect::LeaveMainMenuForOffer),
                }
            } else {
                updater.phase = Phase::Found { package, offer };
                none
            }
        }
        Phase::Downloading {
            release,
            progress,
            result,
        } => match result.try_recv() {
            Ok(Ok(mut finish)) => {
                updater.phase = Phase::Finished;
                let effect = restart(
                    &platform.window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    &release,
                    &mut finish,
                );
                UpdatePoll { next: None, effect }
            }
            Ok(Err(_)) if progress.cancel.load(Ordering::Relaxed) => {
                updater.phase = Phase::Finished;
                none
            }
            Ok(Err(error)) => {
                log::warn!("Updater: updating to {} failed: {error:#}", release.version);
                updater.phase = Phase::Finished;
                show_failure(
                    &platform.window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    strings,
                    settings,
                    release.version,
                    &error,
                );
                none
            }
            Err(TryRecvError::Empty) => {
                if let Some(message_box) = main_menu.shell_message_box_mut()
                    && matches!(message_box.purpose, ShellMessageBoxPurpose::UpdateProgress)
                {
                    message_box.shell_box.body = progress_text(
                        release.version,
                        progress.received.load(Ordering::Relaxed),
                        release.size,
                    );
                }
                updater.phase = Phase::Downloading {
                    release,
                    progress,
                    result,
                };
                UpdatePoll {
                    next: Some(Instant::now() + POLL_INTERVAL),
                    effect: None,
                }
            }
            Err(TryRecvError::Disconnected) => {
                updater.phase = Phase::Finished;
                none
            }
        },
        phase => {
            updater.phase = phase;
            UpdatePoll {
                next: notes::poll_scroll(platform, &renderer.gpu, main_menu, dialogs),
                effect: None,
            }
        }
    }
}

fn start(asked: bool) -> Result<Phase, &'static str> {
    if option_env!("VERA20K_COMMIT").is_none_or(str::is_empty) {
        return Err("VERA:UpdateFromSource");
    }
    let (Some(platform), Some(package)) = (manifest::platform(), install::package()) else {
        return Err("VERA:UpdateNotInstalled");
    };
    let (sender, result) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("vera-update-check".into())
        .spawn(move || {
            let _ = sender.send(fetch::check(Version::current(), platform));
        });
    match spawned {
        Ok(_) => Ok(Phase::Checking {
            package,
            result,
            asked,
            menu_hold: None,
        }),
        Err(error) => {
            log::warn!("Updater: cannot start the check: {error}");
            Err(CHECK_FAILED)
        }
    }
}

const CHECK_FAILED: &str = "VERA:UpdateCheckFailed";

/// Vera Options' Check for Updates, once its page has slid out.
pub fn open_check(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    updater: &mut Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    crate::app::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    match std::mem::take(&mut updater.phase) {
        Phase::Found { package, offer } => {
            updater.phase = Phase::Offered { package, offer };
            open_offer(
                window,
                renderer,
                shell_art,
                chrome,
                main_menu,
                updater,
                dialogs,
                process_assets,
                options_profile,
            );
        }
        Phase::Checking {
            package, result, ..
        } => {
            updater.phase = Phase::Checking {
                package,
                result,
                asked: true,
                menu_hold: None,
            };
            open_checking(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                options_profile,
            );
        }
        Phase::NotStarted | Phase::Finished => match start(true) {
            Ok(phase) => {
                updater.phase = phase;
                open_checking(
                    window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    strings,
                    options_profile,
                );
            }
            Err(reason) => {
                updater.phase = Phase::Finished;
                show_notice(
                    window,
                    renderer,
                    shell_art,
                    main_menu,
                    dialogs,
                    process_assets,
                    strings,
                    options_profile,
                    crate::i18n::tr(reason),
                );
            }
        },
        phase @ (Phase::Offered { .. } | Phase::Downloading { .. }) => {
            updater.phase = phase;
        }
    }
}

fn open_checking(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let cancel = strings.label("TXT_CANCEL", "Cancel");
    crate::app::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        ShellBox::notice(crate::i18n::tr("VERA:UpdateChecking"), cancel),
        ShellMessageBoxPurpose::UpdateCheck,
    );
}

pub fn cancel_check(updater: &mut Updater) {
    if let Phase::Checking { asked, .. } = &mut updater.phase {
        *asked = false;
    }
}

pub fn lobby_outdated(updater: &mut Updater, external_launch: bool) {
    if !external_launch {
        updater.lobby_outdated(|| start(false));
    }
}

/// Show the update offer message box over the empty shell backdrop.
pub fn open_offer(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    updater: &Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
) {
    use crate::i18n::{tr, tr_fill};
    let Phase::Offered { offer, .. } = &updater.phase else {
        return;
    };
    let (question, confirm, skip, changes) = match offer {
        Offer::Update(release) => (
            "VERA:UpdateQuestion",
            "VERA:Update",
            Some("VERA:SkipVersion"),
            release.notes.as_slice(),
        ),
        Offer::Manual { notes, .. } => (
            "VERA:UpdateByHand",
            "VERA:Download",
            Some("VERA:SkipVersion"),
            notes.as_slice(),
        ),
        Offer::NewKey { .. } => ("VERA:UpdateNewKey", "VERA:Download", None, &[][..]),
    };
    let shell_box = ShellBox::message(
        tr_fill(
            "VERA:UpdateAvailable",
            &[
                ("version", &offer.version()),
                ("current", &Version::current()),
                ("question", &tr(question)),
            ],
        ),
        tr(confirm),
        tr("VERA:Later"),
        skip.map(tr).unwrap_or_default(),
    );
    let notes = notes::ReleaseNotes::new(&renderer.bit_font, changes);
    crate::app::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    crate::app::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        shell_box,
        ShellMessageBoxPurpose::UpdateOffer(notes),
    );
}

/// The offer's answer: 0 Update (or Download), 2 Skip This Version, 1 (or
/// Esc/Enter) Later.
pub fn answer_offer(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    updater: &mut Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &mut RetailOptionsProfile,
    answer: usize,
) {
    let Phase::Offered { package, offer } = std::mem::take(&mut updater.phase) else {
        return;
    };
    updater.phase = Phase::Finished;
    match (answer, offer) {
        (0, Offer::Update(release)) => download(
            &platform.window,
            renderer,
            shell_art,
            main_menu,
            updater,
            dialogs,
            process_assets,
            strings,
            settings,
            package,
            release,
        ),
        (0, Offer::Manual { .. }) => open_in_browser(DOWNLOAD_PAGE),
        (0, Offer::NewKey { .. }) => open_in_browser(GITHUB_RELEASES),
        (2, offer @ (Offer::Update(_) | Offer::Manual { .. })) => {
            settings.skip_update(offer.version().to_string());
            if let Some(config) = config.game_config()
                && let Err(error) = settings.commit_skipped_update(config.paths.settings_dir())
            {
                log::warn!("Updater: cannot save the skipped version: {error}");
            }
        }
        _ => {}
    }
}

fn download(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    updater: &mut Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    package: Package,
    release: Release,
) {
    let progress = Arc::new(Progress::default());
    let (sender, result) = mpsc::channel();
    let worker = {
        let progress = Arc::clone(&progress);
        let release = release.clone();
        move || {
            let finish = install::check_replaceable(&package)
                .and_then(|()| install::download_folder())
                .and_then(|folder| {
                    let _ = std::fs::remove_dir_all(&folder);
                    fetch::download(&release, &folder, &progress)
                })
                .and_then(|installer| {
                    anyhow::ensure!(!progress.cancel.load(Ordering::Relaxed), fetch::Cancelled);
                    install::stage(&package, &installer)
                });
            let _ = sender.send(finish);
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("vera-update-download".into())
        .spawn(worker)
    {
        show_failure(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            release.version,
            &anyhow::Error::from(error),
        );
        return;
    }
    open_progress(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        &release,
        0,
    );
    updater.phase = Phase::Downloading {
        release,
        progress,
        result,
    };
}

fn open_progress(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    release: &Release,
    received: u64,
) {
    let cancel = strings.label("TXT_CANCEL", "Cancel");
    crate::app::shell_main_menu::open_shell_message_box(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        options_profile,
        ShellBox::notice(
            progress_text(release.version, received, release.size),
            cancel,
        ),
        ShellMessageBoxPurpose::UpdateProgress,
    );
}

pub fn cancel_download(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    updater: &Updater,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
) {
    let Phase::Downloading {
        release, progress, ..
    } = &updater.phase
    else {
        return;
    };
    let received = progress.received.load(Ordering::Relaxed);
    if received >= release.size {
        let release = release.clone();
        open_progress(
            window,
            renderer,
            shell_art,
            main_menu,
            dialogs,
            process_assets,
            strings,
            options_profile,
            &release,
            received,
        );
        return;
    }
    progress.cancel.store(true, Ordering::Relaxed);
    log::info!("Updater: download cancelled");
}

fn progress_text(version: Version, received: u64, size: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if received >= size {
        return crate::i18n::tr_fill("VERA:UpdateInstalling", &[("version", &version)]);
    }
    crate::i18n::tr_fill(
        "VERA:UpdateDownloading",
        &[
            ("version", &version),
            ("received", &format!("{:.1}", received as f64 / MIB)),
            ("size", &format!("{:.1}", size as f64 / MIB)),
            ("percent", &(received * 100 / size.max(1))),
        ],
    )
}

fn restart(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    release: &Release,
    finish: &mut Command,
) -> Option<UpdateEffect> {
    match finish.spawn() {
        Ok(child) => {
            std::mem::forget(child);
            log::info!("Updater: restarting into VERA20k {}", release.version);
            Some(UpdateEffect::ConfirmQuit)
        }
        Err(error) => {
            log::warn!("Updater: cannot start {:?}: {error}", finish.get_program());
            show_failure(
                window,
                renderer,
                shell_art,
                main_menu,
                dialogs,
                process_assets,
                strings,
                settings,
                release.version,
                &anyhow::Error::from(error),
            );
            None
        }
    }
}

fn show_failure(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    version: Version,
    error: &anyhow::Error,
) {
    let reason = error.downcast_ref::<install::Hint>().map_or_else(
        || crate::i18n::tr("VERA:UpdateTryLater"),
        |hint| hint.0.clone(),
    );
    show_notice(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        crate::i18n::tr_fill(
            "VERA:UpdateFailed",
            &[("version", &version), ("reason", &reason)],
        ),
    );
}

fn show_notice(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    text: String,
) {
    crate::app::shell_main_menu::open_shell_notice(
        window,
        renderer,
        shell_art,
        main_menu,
        dialogs,
        process_assets,
        strings,
        options_profile,
        text,
    );
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;

    fn skipped_release() -> (Package, Offer, Option<Version>) {
        let version = Version::parse("99.0.0").unwrap();
        let offer = Offer::Manual {
            version,
            notes: Vec::new(),
        };
        (Package::AppImage(Default::default()), offer, Some(version))
    }

    #[test]
    fn a_lobby_outdated_checks_again_and_offers_a_skipped_release() {
        let (package, offer, skipped) = skipped_release();
        let mut startup = Updater::default();
        startup.found(package.clone(), offer.clone(), skipped);
        assert!(matches!(startup.phase, Phase::Finished));

        let (_sender, result) = mpsc::channel();
        startup.lobby_outdated(|| {
            Ok(Phase::Checking {
                package: package.clone(),
                result,
                asked: false,
                menu_hold: None,
            })
        });
        assert!(matches!(
            startup.phase,
            Phase::Checking { asked: false, .. }
        ));
        startup.found(package, offer, skipped);
        assert!(matches!(startup.phase, Phase::Found { .. }));
    }

    #[test]
    fn only_the_startup_check_holds_the_first_menu_and_only_briefly() {
        let checking = || {
            let (_sender, result) = mpsc::channel();
            Phase::Checking {
                package: Package::AppImage(Default::default()),
                result,
                asked: false,
                menu_hold: None,
            }
        };
        let start = Instant::now();
        let mut updater = Updater::default();
        updater.begin(checking(), start);
        assert!(updater.holds_main_menu());
        let before = start + MENU_HOLD - Duration::from_millis(1);
        assert_eq!(updater.wait_for_check(before), start + MENU_HOLD);
        assert!(updater.holds_main_menu());
        updater.wait_for_check(start + MENU_HOLD);
        assert!(!updater.holds_main_menu());

        updater.phase = Phase::Finished;
        updater.lobby_outdated(|| Ok(checking()));
        assert!(matches!(updater.phase, Phase::Checking { .. }));
        assert!(!updater.holds_main_menu());
    }

    #[test]
    fn pending_offer_predicate_only_fires_in_found_phase() {
        let (package, offer, _) = skipped_release();
        let mut updater = Updater::default();
        assert!(!updater.has_pending_offer());
        updater.found(package, offer, None);
        assert!(updater.has_pending_offer());
        updater.phase = Phase::Finished;
        assert!(!updater.has_pending_offer());
    }
}
