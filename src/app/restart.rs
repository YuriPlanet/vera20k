//! Starting the game again once this copy has shut down, for a change that
//! only a fresh start applies: the active mod or game edition, or the game
//! folder after a start that found no game.
//!
//! The screen that asks for it keeps the request with the process's exit
//! (`ProcessExit::ask_restart`); the event loop's end hands it to
//! `entry::finish` (`entry::RunEnd`). The copy that is leaving first saves its
//! settings (a failed start has none to save), lets go of its files and closes
//! its log, as on any Exit Game;
//! starting the next copy is the last thing it does ([`start_again`], from
//! `entry::finish`). So the two never write VERA.INI against each other, and
//! Windows' one-copy gate (`util::single_instance`) is open again. The
//! updater's restart (`updater::install`) is its own: it also puts the new
//! version in place.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

/// What the next copy starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// The Mods page kept a new mod choice.
    Mod,
    /// The main menu switched the game edition: use the saved edition
    /// instead of repeating a launch's `-ra2` override. `encrypted` is true
    /// when the active mod that stays selected across the edition switch uses
    /// encrypted content.
    Edition { encrypted: bool },
    /// The startup error card's Try Again: the app bundle or the AppImage
    /// looks for the game again, as this copy started.
    GameFolder,
}

impl Restart {
    /// Whether the restarted child keeps the same encrypted launch context and
    /// should receive the launcher's content decoder handoff.
    fn should_pass_decoder(self) -> bool {
        match self {
            // Switching to a different mod on the Mods page must never forward
            // the current launcher session's decoder or keys to another mod.
            Self::Mod => false,
            // Edition switch keeps the same active mod (`--mod` / `[Paths] Mod`);
            // forward the decoder only when that active mod uses encrypted content.
            Self::Edition { encrypted } => encrypted,
            // Startup error "Try Again" retries the same launcher-started launch
            // with all original switches intact once the game folder is located.
            Self::GameFolder => true,
        }
    }
}

/// The last act of a copy that shut down in the ordinary way and asked for
/// `restart`: start the next one. A failure only goes to the log; the choice
/// that asked for the restart is kept, and the next start by hand uses it.
pub fn start_again(restart: Restart) {
    // Android starts and ends an app by its own rules.
    if cfg!(target_os = "android") {
        return;
    }
    let started = std::env::current_exe().and_then(|executable| {
        let package = crate::app::app_bundle::package_path();
        // `open` hands an app bundle no standard input: that copy starts
        // without the launcher's content decoder.
        let piped = !package
            .as_ref()
            .is_some_and(|bundle| bundle.extension().is_some_and(|kind| kind == "app"));
        let mut command = command(
            restart,
            std::env::args_os().skip(1).collect(),
            package,
            executable,
        );
        let passing = piped
            && restart.should_pass_decoder()
            && crate::util::content_crypt::pass_to_child(&mut command);
        crate::util::logging::close_file_logger_for_restart();
        let mut child = command.spawn()?;
        if passing {
            // Exiting immediately would terminate the writer in the middle of the handoff.
            let handed =
                crate::util::content_crypt::finish_pass_to_child(&mut child).and_then(|done| {
                    match done.recv_timeout(std::time::Duration::from_secs(10)) {
                        Ok(result) => result,
                        Err(error) => Err(std::io::Error::other(error)),
                    }
                });
            if let Err(error) = handed {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        Ok(child)
    });
    match started {
        Ok(_) => crate::util::logging::log_after_file_writer_stop(
            log::Level::Info,
            module_path!(),
            "Starting VERA20k again",
        ),
        Err(error) => crate::util::logging::log_after_file_writer_stop(
            log::Level::Warn,
            module_path!(),
            &format!("Could not start VERA20k again: {error}"),
        ),
    }
}

/// Relaunch with the unrelated arguments intact. Only drop the switch that
/// would override the choice just saved.
/// `package` is the app bundle or AppImage this copy runs from, if any.
fn command(
    restart: Restart,
    args: Vec<OsString>,
    package: Option<PathBuf>,
    executable: PathBuf,
) -> Command {
    // A packaged app may have changed working directory since launch. The
    // content decoder's switch is the caller's to give again.
    let args: Vec<OsString> = args
        .into_iter()
        .filter(|arg| arg != crate::util::content_crypt::STDIN_FLAG)
        .collect();
    let args = restart_args(args, crate::util::config::requested_settings_dir());
    let args = match restart {
        Restart::Mod => {
            crate::app::mods::take_switch(args).map_or_else(|_| Vec::new(), |(_, rest)| rest)
        }
        Restart::Edition { .. } => args
            .into_iter()
            .filter(|arg| !arg.eq_ignore_ascii_case("-ra2"))
            .collect(),
        Restart::GameFolder => args,
    };
    let mut command = match package {
        // The app bundle: a new copy, brought forward, while this one is
        // still on its way out.
        Some(bundle) if bundle.extension().is_some_and(|kind| kind == "app") => {
            let mut open = Command::new("/usr/bin/open");
            open.arg("-n").arg(bundle);
            if !args.is_empty() {
                open.arg("--args");
            }
            open
        }
        Some(image) => crate::app::app_bundle::app_image_start(&image),
        None => Command::new(executable),
    };
    command.args(args);
    command
}

fn restart_args(mut args: Vec<OsString>, directory: Option<&std::path::Path>) -> Vec<OsString> {
    if let Some(dir) = directory
        && let Some(i) = args.iter().position(|arg| arg == "--settings-dir")
        && let Some(value) = args.get_mut(i + 1)
    {
        *value = dir.as_os_str().to_owned();
    }
    args
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_survives_a_changed_working_folder() {
        let args = ["--settings-dir", "relative", "-WIN"]
            .map(Into::into)
            .to_vec();
        let next = restart_args(args, Some(std::path::Path::new("/original/relative")));
        assert_eq!(next, ["--settings-dir", "/original/relative", "-WIN"]);
    }

    #[test]
    fn edition_restart_removes_only_the_ra2_override() {
        let args = ["-Ra2", "--mod", "Winter War", "-WIN", "-ra2"]
            .map(Into::into)
            .to_vec();
        let next = command(
            Restart::Edition { encrypted: false },
            args,
            None,
            "/games/vera20k".into(),
        );
        assert_eq!(
            next.get_args().collect::<Vec<_>>(),
            ["--mod", "Winter War", "-WIN"]
        );
    }

    /// A copy started with `--mod` must not hand the switch on: it would win
    /// over the choice the Mods page just kept.
    #[test]
    fn the_next_copy_starts_as_this_one_did_without_its_mod_switch() {
        let args: Vec<OsString> = ["--mod", "Winter War", "-WIN"].map(Into::into).to_vec();
        let plain = command(Restart::Mod, args.clone(), None, "/games/vera20k".into());
        assert_eq!(plain.get_program(), "/games/vera20k");
        assert_eq!(plain.get_args().collect::<Vec<_>>(), ["-WIN"]);

        let bundle = "/Applications/VERA20K.app";
        let opened = command(Restart::Mod, args, Some(bundle.into()), "/unused".into());
        assert_eq!(opened.get_program(), "/usr/bin/open");
        assert_eq!(
            opened.get_args().collect::<Vec<_>>(),
            ["-n", bundle, "--args", "-WIN"]
        );

        let image = command(
            Restart::Mod,
            Vec::new(),
            Some("/games/VERA20K.AppImage".into()),
            "/unused".into(),
        );
        assert_eq!(image.get_program(), "/games/VERA20K.AppImage");
        assert!(
            image
                .get_envs()
                .any(|(name, value)| name == "APPIMAGE" && value.is_none())
        );
    }

    #[test]
    fn content_decoder_handoff_is_scoped_to_matching_encrypted_restart_targets() {
        assert!(!Restart::Mod.should_pass_decoder());
        assert!(!Restart::Edition { encrypted: false }.should_pass_decoder());
        assert!(Restart::Edition { encrypted: true }.should_pass_decoder());
        assert!(Restart::GameFolder.should_pass_decoder());
    }

    /// Try Again on the startup error card changes no choice: the next copy
    /// starts with every switch this one had.
    #[test]
    fn a_game_folder_restart_keeps_every_switch() {
        let args: Vec<OsString> = ["--mod", "Winter War", "-ra2"].map(Into::into).to_vec();
        let image = command(
            Restart::GameFolder,
            args,
            Some("/games/VERA20K.AppImage".into()),
            "/unused".into(),
        );
        assert_eq!(image.get_program(), "/games/VERA20K.AppImage");
        assert_eq!(
            image.get_args().collect::<Vec<_>>(),
            ["--mod", "Winter War", "-ra2"]
        );
    }
}
