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
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// The Replays page plays a CnCNet client's recording. The client's own
    /// files, edition and engine extensions hold for a whole launch, so the
    /// recording gets one. `encrypted` is as for an edition: the copy does
    /// not use the active mod, but hands the decoder back.
    Recording {
        path: PathBuf,
        ra2_dir: PathBuf,
        encrypted: bool,
    },
    /// The recording was left, or did not start for the reason in `problem`:
    /// back to the launch that started it, on the Replays page.
    ReplayList { problem: Option<String> },
}

/// Follows a recording's own switches; the arguments after it are the ordinary
/// launch's, which [`Restart::ReplayList`] starts again.
pub const FROM_REPLAY_LIST: &str = "--from-replay-list";

/// Opens the Replays page at the recording named next: the copy that was to
/// play it has ended.
const OPEN_REPLAYS: &str = "--open-replays";
/// Why that copy could not play it.
const RECORDING_PROBLEM: &str = "--recording-problem";

/// The Replays page a copy of the game starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenReplays {
    pub recording: PathBuf,
    /// Why the recording did not start, if it did not.
    pub problem: Option<String>,
}

/// Splits the page to start on from a launch's other arguments.
pub fn take_open_replays(args: Vec<OsString>) -> (Option<OpenReplays>, Vec<OsString>) {
    let (mut recording, mut problem) = (None, None);
    let mut rest = Vec::with_capacity(args.len());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == OPEN_REPLAYS {
            recording = args.next().map(PathBuf::from);
        } else if arg == RECORDING_PROBLEM {
            problem = args.next().map(|text| text.to_string_lossy().into_owned());
        } else {
            rest.push(arg);
        }
    }
    (
        recording.map(|recording| OpenReplays { recording, problem }),
        rest,
    )
}

/// Whether a restart can hand on the launcher's content decoder. macOS opens
/// an app bundle without a standard input to give it by.
pub fn hands_on_decoder() -> bool {
    pipes_input(crate::app::app_bundle::package_path().as_deref())
}

fn pipes_input(package: Option<&std::path::Path>) -> bool {
    !package
        .and_then(std::path::Path::extension)
        .is_some_and(|kind| kind == "app")
}

impl Restart {
    /// Whether the restarted child keeps the same encrypted launch context and
    /// should receive the launcher's content decoder handoff.
    fn should_pass_decoder(&self) -> bool {
        match self {
            // Switching to a different mod on the Mods page must never forward
            // the current launcher session's decoder or keys to another mod.
            Self::Mod => false,
            // Edition switch keeps the same active mod (`--mod` / `[Paths] Mod`);
            // forward the decoder only when that active mod uses encrypted content.
            Self::Edition { encrypted } => *encrypted,
            // Startup error "Try Again" retries the same launcher-started launch
            // with all original switches intact once the game folder is located.
            Self::GameFolder => true,
            // There and back again the active mod stays the same.
            Self::Recording { encrypted, .. } => *encrypted,
            Self::ReplayList { .. } => true,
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
        let piped = pipes_input(package.as_deref());
        let mut command = command(
            &restart,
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
    restart: &Restart,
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
    // The page this copy opened on is not the next one's.
    let (_, args) = take_open_replays(args);
    let args = match restart {
        Restart::Mod => {
            crate::app::mods::take_switch(args).map_or_else(|_| Vec::new(), |(_, rest)| rest)
        }
        Restart::Edition { .. } => args
            .into_iter()
            .filter(|arg| !arg.eq_ignore_ascii_case("-ra2"))
            .collect(),
        Restart::GameFolder => args,
        // A packaged app starts in another folder than this copy is in.
        Restart::Recording { path, ra2_dir, .. } => [
            OsString::from("--replay"),
            absolute(path),
            "--ra2-dir".into(),
            absolute(ra2_dir),
            FROM_REPLAY_LIST.into(),
        ]
        .into_iter()
        .chain(args)
        .collect(),
        // This copy's own arguments are those of `Restart::Recording` above.
        Restart::ReplayList { problem } => [OPEN_REPLAYS.into()]
            .into_iter()
            .chain(args.get(1).cloned())
            .chain((problem.iter()).flat_map(|problem| {
                let folders = known_folders([args.get(1), args.get(3)]);
                [RECORDING_PROBLEM.into(), reason(problem, folders).into()]
            }))
            .chain(
                args.iter()
                    .skip_while(|arg| *arg != FROM_REPLAY_LIST)
                    .skip(1)
                    .cloned(),
            )
            .collect(),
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

/// How much of a reason the next copy is given: a box shows no more, and
/// Windows starts no program with too long a command line.
const REASON_CHARS: usize = 240;

/// `problem` on one short line, without the names of `folders`: other programs
/// can read a command line.
fn reason(problem: &str, folders: Vec<PathBuf>) -> String {
    let mut names: Vec<String> = folders
        .into_iter()
        // A whole drive names nobody.
        .filter(|folder| folder.parent().is_some())
        .flat_map(|folder| [folder.canonicalize().ok(), Some(folder)])
        .flatten()
        .map(|folder| folder.to_string_lossy().into_owned())
        .collect();
    // A folder inside another goes first.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut text = problem.to_owned();
    for name in &names {
        for inside in ['/', '\\'] {
            text = text.replace(&format!("{name}{inside}"), "");
        }
        text = text.replace(name.as_str(), "...");
    }
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(REASON_CHARS)
        .collect()
}

/// The folders an error of a recording's copy may name: those of the
/// `recording` and the game, and this program's own.
fn known_folders([recording, game]: [Option<&OsString>; 2]) -> Vec<PathBuf> {
    let near = recording.map(PathBuf::from).unwrap_or_default();
    let own = [
        std::env::current_dir().ok(),
        (std::env::current_exe().ok()).and_then(|file| Some(file.parent()?.to_owned())),
        crate::util::config::requested_settings_dir().map(Into::into),
        Some(std::env::temp_dir()),
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("USERPROFILE").map(PathBuf::from),
    ];
    near.ancestors()
        .skip(1)
        .take(2)
        .map(Into::into)
        .chain(game.map(PathBuf::from))
        .chain(own.into_iter().flatten())
        .filter(|folder: &PathBuf| folder.is_absolute())
        .collect()
}

fn absolute(path: &std::path::Path) -> OsString {
    std::path::absolute(path).map_or_else(|_| path.into(), Into::into)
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

    /// Watching a recording and leaving it brings back the launch it was
    /// started from, whatever that launch was given.
    #[test]
    fn a_recording_gets_its_own_launch_and_the_list_the_former_one() {
        let own = [
            "-ra2",
            "--mod",
            "Winter War",
            "--settings-dir",
            "/set",
            "-WIN",
        ];
        let watch = Restart::Recording {
            path: "/games/Replays/a b.yrrp".into(),
            ra2_dir: "/games".into(),
            encrypted: false,
        };
        let list = Restart::ReplayList { problem: None };
        let given = |restart: &Restart, args: Vec<OsString>| -> Vec<OsString> {
            let next = command(restart, args, None, "/games/vera20k".into());
            next.get_args().map(OsString::from).collect()
        };
        let watching = given(&watch, own.map(Into::into).to_vec());
        let start = ["--replay", "/games/Replays/a b.yrrp", "--ra2-dir", "/games"];
        assert_eq!(watching[..4], start);
        assert_eq!(watching[4], FROM_REPLAY_LIST);
        assert_eq!(watching[5..], own);
        // Back on the page, at the recording.
        let back = given(&list, watching.clone());
        let (page, former) = take_open_replays(back.clone());
        let mut expected = OpenReplays {
            recording: "/games/Replays/a b.yrrp".into(),
            problem: None,
        };
        assert_eq!(page.as_ref(), Some(&expected));
        assert_eq!(former, own);
        expected.problem = Some("it is damaged".into());
        let failed = Restart::ReplayList {
            problem: expected.problem.clone(),
        };
        let failed = given(&failed, watching.clone());
        assert_eq!(
            take_open_replays(failed.clone()),
            (Some(expected), own.map(Into::into).to_vec())
        );
        assert_eq!(given(&watch, failed), watching);
        // The next copy, whatever starts it, does not open there again.
        assert_eq!(given(&watch, back.clone()), watching);
        assert_eq!(given(&Restart::GameFolder, back), own);
        let plain = given(&list, given(&watch, Vec::new()));
        assert_eq!(take_open_replays(plain).1, Vec::<OsString>::new());
    }

    /// A command line is limited, and other programs can read it.
    #[test]
    fn the_reason_handed_back_is_short_and_names_no_folder() {
        let home = tempfile::tempdir().unwrap();
        let game = home.path().join("my games");
        let client = game.join("Replays");
        std::fs::create_dir_all(&client).unwrap();
        let handed = |problem: &str| {
            let list = Restart::ReplayList {
                problem: Some(problem.into()),
            };
            let args = ["--replay".into(), client.join("a.yrrp").into()]
                .into_iter()
                .chain([
                    "--ra2-dir".into(),
                    game.clone().into(),
                    FROM_REPLAY_LIST.into(),
                ]);
            let next = command(&list, args.collect(), None, "/games/vera20k".into());
            let next = next.get_args().map(OsString::from).collect();
            take_open_replays(next).0.unwrap().problem.unwrap()
        };
        let (file, whole) = (game.join("ares.mix"), game.canonicalize().unwrap());
        assert_eq!(
            handed(&format!(
                "read {}: no\0such\nfile in {}",
                file.display(),
                whole.display()
            )),
            "read ares.mix: no such file in ..."
        );
        let working = std::env::current_dir().unwrap().join("logs");
        assert_eq!(handed(&format!("read {}", working.display())), "read logs");
        assert_eq!(handed(&"长".repeat(40_000)), "长".repeat(REASON_CHARS));
    }

    #[test]
    fn a_recordings_launch_names_whole_paths() {
        let watch = Restart::Recording {
            path: "replays/match.yrrp".into(),
            ra2_dir: "game".into(),
            encrypted: false,
        };
        let next = command(&watch, Vec::new(), None, "/games/vera20k".into());
        let args: Vec<_> = next.get_args().map(std::path::Path::new).collect();
        let here = std::env::current_dir().unwrap();
        assert_eq!(args[1], here.join("replays/match.yrrp"));
        assert_eq!(args[3], here.join("game"));
    }

    #[test]
    fn edition_restart_removes_only_the_ra2_override() {
        let args = ["-Ra2", "--mod", "Winter War", "-WIN", "-ra2"]
            .map(Into::into)
            .to_vec();
        let next = command(
            &Restart::Edition { encrypted: false },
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
        let plain = command(&Restart::Mod, args.clone(), None, "/games/vera20k".into());
        assert_eq!(plain.get_program(), "/games/vera20k");
        assert_eq!(plain.get_args().collect::<Vec<_>>(), ["-WIN"]);

        let bundle = "/Applications/VERA20K.app";
        let opened = command(&Restart::Mod, args, Some(bundle.into()), "/unused".into());
        assert_eq!(opened.get_program(), "/usr/bin/open");
        assert_eq!(
            opened.get_args().collect::<Vec<_>>(),
            ["-n", bundle, "--args", "-WIN"]
        );

        let image = command(
            &Restart::Mod,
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
        let watch = |encrypted| Restart::Recording {
            path: "match.yrrp".into(),
            ra2_dir: "game".into(),
            encrypted,
        };
        assert!(!watch(false).should_pass_decoder());
        assert!(watch(true).should_pass_decoder());
        // The copy has a decoder only if that launch gave it one.
        assert!(Restart::ReplayList { problem: None }.should_pass_decoder());
        let runs_from = |path: &str| pipes_input(Some(std::path::Path::new(path)));
        assert!(pipes_input(None) && runs_from("/games/VERA20K.AppImage"));
        assert!(!runs_from("/Applications/VERA20K.app"));
    }

    /// Try Again on the startup error card changes no choice: the next copy
    /// starts with every switch this one had.
    #[test]
    fn a_game_folder_restart_keeps_every_switch() {
        let args: Vec<OsString> = ["--mod", "Winter War", "-ra2"].map(Into::into).to_vec();
        let image = command(
            &Restart::GameFolder,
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
