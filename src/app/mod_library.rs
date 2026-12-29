//! The Get Mods page's state: what the mod library offers
//! (docs/en/lobby-protocol.md, "The mod library"), and how each of its mods
//! stands next to the installed ones. `util::mod_library` reads the catalog
//! and brings a mod to disk; `app::shell_get_mods` is the page.
//!
//! The library is only asked once the player opens the page. Its list is kept
//! for the run and read again each time the page opens, which costs one small
//! answer while nothing has changed.

use std::cmp::Ordering;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Context;

use crate::app::lobby_http::Catalog;
use crate::app::mods::Listed;
use crate::app::worker::Phase;
use crate::util::mod_library::{LibraryMod, PackageKind, read_catalog};
use crate::util::time::{Duration, Instant};
use crate::util::version::{GAME_VERSION, compare_versions, version_serves};

const POLL_INTERVAL: Duration = Duration::from_millis(50);

const CATALOG: Catalog = Catalog {
    path: "/v1/mods/catalog",
    file: "ModLibrary.json",
    tag_file: "ModLibrary.etag",
    // An entry is at most about 2 KB.
    max_bytes: 8 * 1024 * 1024,
};

/// How a mod of the library stands on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Not installed.
    Available,
    /// An older version is installed.
    Newer,
    /// This version or a later one is installed.
    Installed,
    /// This VERA20K is too old for it.
    Unplayable,
}

impl Standing {
    pub fn of(offered: &LibraryMod, installed: &[Listed]) -> Self {
        let mine: Vec<Option<Ordering>> = installed
            .iter()
            .filter(|row| row.name.as_ref() == Some(&offered.name))
            .map(|row| compare_versions(row.version.as_deref()?, &offered.version))
            .collect();
        let needs = offered.needs.as_deref();
        if mine.iter().any(|mine| mine.is_some_and(Ordering::is_ge)) {
            Self::Installed
        } else if needs.is_some_and(|needs| !version_serves(GAME_VERSION, needs)) {
            Self::Unplayable
        } else if !mine.is_empty() && mine.iter().all(|mine| *mine == Some(Ordering::Less)) {
            Self::Newer
        } else {
            Self::Available
        }
    }

    pub fn can_download(self) -> bool {
        matches!(self, Self::Available | Self::Newer)
    }
}

#[derive(Default)]
pub struct ModLibrary {
    phase: Phase<Vec<LibraryMod>>,
    mods: Vec<LibraryMod>,
    bots: Vec<String>,
    copilots: Vec<String>,
    open: bool,
    /// The folder last installed from here, which the Mods page then picks.
    added: Option<String>,
}

impl ModLibrary {
    /// Whether the Get Mods page shows.
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        if matches!(self.phase, Phase::Ready) {
            self.phase = Phase::NotStarted;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn mods(&self) -> &[LibraryMod] {
        &self.mods
    }

    pub fn refresh_modules(&mut self, settings: &Path) {
        self.bots = crate::bot_files::list_wasm_files_in_dir(&settings.join("Bots"));
        self.copilots = crate::bot_files::list_wasm_files_in_dir(&settings.join("Copilots"));
    }

    pub fn standing(&self, offered: &LibraryMod, installed: &[Listed]) -> Standing {
        let files = match offered.kind {
            PackageKind::Mod => return Standing::of(offered, installed),
            PackageKind::Bot => &self.bots,
            PackageKind::Copilot => &self.copilots,
        };
        let mut older = false;
        for file in files {
            let Some((name, version)) = file
                .get(..file.len().saturating_sub(5))
                .and_then(|stem| stem.rsplit_once(' '))
            else {
                continue;
            };
            if name.eq_ignore_ascii_case(&offered.name)
                && let Some(order) = compare_versions(version, &offered.version)
            {
                if order.is_ge() {
                    return Standing::Installed;
                }
                older = true;
            }
        }
        if offered
            .needs
            .as_deref()
            .is_some_and(|v| !version_serves(GAME_VERSION, v))
        {
            Standing::Unplayable
        } else if older {
            Standing::Newer
        } else {
            Standing::Available
        }
    }

    pub fn set_added(&mut self, folder: String) {
        self.added = Some(folder);
    }

    pub fn take_added(&mut self) -> Option<String> {
        self.added.take()
    }

    /// Whether the library has yet to answer.
    pub fn is_loading(&self) -> bool {
        matches!(self.phase, Phase::NotStarted | Phase::Fetching { .. })
    }

    /// What the page says in place of an empty list.
    pub fn empty_hint(&self) -> Option<String> {
        let key = match self.phase {
            _ if !self.mods.is_empty() => return None,
            _ if self.is_loading() => "VERA:GetModsLoading",
            Phase::Ready => "VERA:GetModsEmpty",
            _ => "VERA:GetModsUnavailable",
        };
        Some(crate::i18n::tr(key))
    }

    /// Reads the catalog while the page shows, keeping a copy in `cache`.
    /// Whether what the page shows has changed.
    pub fn poll(&mut self, cache: &Path) -> bool {
        let read = self.phase.poll(self.open, || {
            let cache = cache.to_path_buf();
            let work = move |_: &AtomicBool| {
                let body = CATALOG.read(&cache)?;
                // A damaged cached copy is read again in full next time.
                read_catalog(&body)
                    .inspect_err(|_| CATALOG.forget(&cache))
                    .context("the mod library's list cannot be read")
            };
            crate::app::worker::spawn("vera-mod-library", Arc::new(AtomicBool::new(false)), work)
        });
        match read {
            Some(Ok(mods)) => {
                log::info!("The mod library lists {} mods", mods.len());
                self.mods = mods;
                self.refresh_modules(cache);
            }
            Some(Err(error)) => log::info!("The mod library is unavailable: {error:#}"),
            None => return false,
        }
        true
    }

    /// When [`Self::poll`] has something to do again.
    pub fn next_poll(&self) -> Option<Instant> {
        self.phase.next(Instant::now() + POLL_INTERVAL, self.open)
    }
}

/// The library's file of `offered`, from a byte on, for
/// `util::mod_library::prepare`.
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
pub fn open_file(
    offered: &LibraryMod,
    from: u64,
) -> std::io::Result<crate::util::mod_library::Body> {
    let path = format!("/v1/mods/files/{}", offered.sha256);
    let answer = crate::app::lobby_http::lobby_get_from(&path, from);
    file_in(answer.map_err(std::io::Error::other)?)
}

/// What the library's answer to [`open_file`] brings of the file.
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "android"
))]
fn file_in(
    answer: crate::app::lobby_http::LobbyAnswer,
) -> std::io::Result<crate::util::mod_library::Body> {
    use std::io::{Error, ErrorKind};
    let from = match (answer.status, answer.from) {
        (200, _) => 0,
        (206, Some(start)) => start,
        (404, _) => {
            return Err(Error::new(
                ErrorKind::NotFound,
                "This mod is no longer in the library.",
            ));
        }
        (status, _) => return Err(Error::other(format!("the mod library answered {status}"))),
    };
    Ok(crate::util::mod_library::Body {
        from,
        bytes: answer.body,
    })
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    fn offered(version: &str, needs: Option<&str>) -> LibraryMod {
        LibraryMod {
            kind: PackageKind::Mod,
            name: "Snow Rhino".into(),
            version: version.into(),
            author: None,
            about: None,
            terms: None,
            needs: needs.map(str::to_owned),
            file_name: format!("Snow Rhino {version}.zip"),
            sha256: "a".repeat(64),
            byte_length: 1,
            installed_length: 1,
        }
    }

    #[test]
    fn version_status_is_separate_for_mods_bots_and_copilots() {
        let mut library = ModLibrary::default();
        let mut item = offered("1.2", None);
        item.kind = PackageKind::Bot;
        item.file_name = "Snow Rhino 1.2.wasm".into();
        let mods = [Listed::for_test("Snow Rhino", "2.0")];
        assert_eq!(library.standing(&item, &mods), Standing::Available);
        library.bots.push("snow rhino 1.1.wasm".into());
        assert_eq!(library.standing(&item, &mods), Standing::Newer);
        item.kind = PackageKind::Copilot;
        assert_eq!(library.standing(&item, &mods), Standing::Available);
        library.copilots.push("Snow Rhino 1.2.wasm".into());
        assert_eq!(library.standing(&item, &mods), Standing::Installed);
        item.kind = PackageKind::Bot;
        item.needs = Some("999.0.0".into());
        assert_eq!(library.standing(&item, &mods), Standing::Unplayable);
        item.needs = None;
        library.bots.push("Snow Rhino 1.10.wasm".into());
        assert_eq!(library.standing(&item, &mods), Standing::Installed);
    }

    #[test]
    fn a_library_mod_is_offered_unless_it_is_here_or_this_game_is_too_old_for_it() {
        let have = |versions: &[&str]| -> Vec<Listed> {
            versions
                .iter()
                .map(|version| Listed::for_test("Snow Rhino", version))
                .chain([Listed::for_test("Another", "9.0.0")])
                .collect()
        };
        for (version, needs, installed, standing) in [
            ("1.2.0", None, vec![], Standing::Available),
            ("1.2.0", None, vec!["1.1.0"], Standing::Newer),
            ("1.2.0", None, vec!["1.1.0", "1.2.0"], Standing::Installed),
            ("1.2.0", None, vec!["1.3.0"], Standing::Installed),
            ("1.2.0", None, vec!["1.1.0", "1.3.0"], Standing::Installed),
            // As VERA20k Extended counts its versions.
            ("3.2", None, vec!["3.1"], Standing::Newer),
            ("3.2", None, vec!["3.2.0"], Standing::Installed),
            ("3.2", None, vec!["3.10"], Standing::Installed),
            // Versions that are not numbers claim nothing.
            ("1.2b", None, vec!["1.1.0"], Standing::Available),
            ("1.2.0", None, vec!["beta"], Standing::Available),
            ("1.2.0", Some("999.0.0"), vec![], Standing::Unplayable),
            ("1.2.0", Some("0.1.0"), vec![], Standing::Available),
            // Installed counts even where this game cannot play it.
            ("1.2.0", Some("999.0.0"), vec!["1.2.0"], Standing::Installed),
            ("1.2.0", Some("999.0.0"), vec!["1.3.0"], Standing::Installed),
        ] {
            assert_eq!(
                Standing::of(&offered(version, needs), &have(&installed)),
                standing,
                "{version} {needs:?} {installed:?}"
            );
        }
    }

    #[test]
    fn a_download_takes_what_an_answer_says_it_brings_and_only_404_ends_it() {
        use std::io::ErrorKind;
        let start = |status, from| {
            let body = Box::new(std::io::empty());
            file_in(crate::app::lobby_http::LobbyAnswer {
                status,
                etag: None,
                from,
                body,
            })
            .map(|file| file.from)
            .map_err(|error| error.kind())
        };
        assert_eq!(start(200, None), Ok(0));
        assert_eq!(start(206, Some(70)), Ok(70));
        assert_eq!(start(404, None), Err(ErrorKind::NotFound));
        for (status, from) in [(206, None), (302, None), (416, None), (503, None)] {
            assert_eq!(start(status, from), Err(ErrorKind::Other), "{status}");
        }
    }
}
