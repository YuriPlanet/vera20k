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

use anyhow::{Context, Result, bail, ensure};

use crate::assets::asset_manager::ClientArchives;
use crate::assets::mix_archive::MixArchive;

use super::Recording;

/// Reads the archives from the first of `folders` that has each, as recorded.
pub fn open(recording: &Recording, folders: &[&Path]) -> Result<ClientArchives> {
    let load = |name| {
        let bytes = find(recording, name, folders)?;
        MixArchive::from_bytes(bytes).with_context(|| format!("open {name}"))
    };
    Ok(ClientArchives {
        ra2mode: recording
            .settings
            .ra2_mode
            .then(|| load("ra2mode.mix"))
            .transpose()?,
        cncnet: load("cncnet.mix")?,
        ares: load("ares.mix")?,
    })
}

fn find(recording: &Recording, name: &str, folders: &[&Path]) -> Result<Vec<u8>> {
    let version = recording.client.version();
    let expected = recording
        .client_files
        .iter()
        .find_map(|(file, sha1)| file.eq_ignore_ascii_case(name).then_some(sha1))
        .with_context(|| format!("the recording does not say which {name} it was played with"))?;
    let mut other = false;
    for folder in folders {
        let path = folder.join(name);
        if !path.is_file() {
            continue;
        }
        let bytes = crate::util::file_system::read(&path)
            .with_context(|| format!("read {}", path.display()))?;
        if sha1_hex(&bytes).eq_ignore_ascii_case(expected) {
            return Ok(bytes);
        }
        other = true;
    }
    ensure!(
        !other,
        "{name} differs from the one this recording was played with; \
         it needs the {name} of CnCNet client {version}"
    );
    bail!(
        "{name} of CnCNet client {version} is missing; \
         name your CnCNet folder with --client-dir"
    )
}

fn sha1_hex(bytes: &[u8]) -> String {
    crate::util::sha1::sha1_bytes(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
