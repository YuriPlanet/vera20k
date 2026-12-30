//! The archives a recording's client added to the game. VERA ships none of
//! them: they come from the player's own CnCNet folder, and only the exact
//! files the recording was played with will do.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::path::Path;

use anyhow::{Context, Result};

use crate::assets::asset_manager::ClientArchives;
use crate::assets::mix_archive::MixArchive;

use super::{Recording, RecordingError};
/// Why a recording's client archives cannot be used: every one that is not
/// there, and the client release that has them.
#[derive(Debug, PartialEq, Eq)]
pub struct ArchiveError {
    pub client: &'static str,
    pub missing: Vec<&'static str>,
    /// Found, but not the ones the recording was played with.
    pub different: Vec<&'static str>,
}

impl std::error::Error for ArchiveError {}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            client,
            missing,
            different,
        } = self;
        if !missing.is_empty() {
            write!(
                f,
                "files of CnCNet client {client} are missing: {}; \
                 name your CnCNet folder with --client-dir",
                missing.join(", ")
            )?;
        }
        if !different.is_empty() {
            let gap = if missing.is_empty() { "" } else { "; " };
            write!(
                f,
                "{gap}what was found differs from the files this recording was \
                 played with; it needs {} of CnCNet client {client}",
                different.join(", ")
            )?;
        }
        Ok(())
    }
}

/// Reads the archives from the first of `folders` that has each, as recorded.
/// The error is an [`ArchiveError`] for files that are not there and a
/// [`RecordingError`] for a recording that does not name them rightly.
pub fn open(recording: &Recording, folders: &[&Path]) -> Result<ClientArchives> {
    let mut error = ArchiveError {
        client: recording.client.version(),
        missing: Vec::new(),
        different: Vec::new(),
    };
    let mut load = |name: &'static str| {
        let bytes = match find(recording, name, folders)? {
            Found::Same(bytes) => bytes,
            Found::Other => {
                error.different.push(name);
                return Ok(None);
            }
            Found::Nothing => {
                error.missing.push(name);
                return Ok(None);
            }
        };
        // It is the very file the recording names, and no archive.
        let archive = MixArchive::from_bytes(bytes).map_err(|_| CLIENT_FILES)?;
        anyhow::Ok(Some(archive))
    };
    let ra2mode = match recording.settings.ra2_mode {
        true => load("ra2mode.mix")?,
        false => None,
    };
    let (cncnet, ares) = (load("cncnet.mix")?, load("ares.mix")?);
    match (cncnet, ares) {
        (Some(cncnet), Some(ares)) if error.missing.is_empty() && error.different.is_empty() => {
            Ok(ClientArchives {
                ra2mode,
                cncnet,
                ares,
            })
        }
        _ => Err(error.into()),
    }
}

const CLIENT_FILES: RecordingError = RecordingError::Damaged("list of client files");

enum Found {
    Same(Vec<u8>),
    /// Only files of that name that are not the recorded one.
    Other,
    Nothing,
}

fn find(recording: &Recording, name: &str, folders: &[&Path]) -> Result<Found> {
    let expected = recording
        .client_files
        .iter()
        .find_map(|(file, sha1)| file.eq_ignore_ascii_case(name).then_some(sha1))
        .ok_or(CLIENT_FILES)?;
    let mut found = Found::Nothing;
    for folder in folders {
        let path = folder.join(name);
        if !path.is_file() {
            continue;
        }
        let bytes = crate::util::file_system::read(&path)
            .with_context(|| format!("read {}", path.display()))?;
        if sha1_hex(&bytes).eq_ignore_ascii_case(expected) {
            return Ok(Found::Same(bytes));
        }
        found = Found::Other;
    }
    Ok(found)
}

fn sha1_hex(bytes: &[u8]) -> String {
    crate::util::sha1::sha1_bytes(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
