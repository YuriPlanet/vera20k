//! Which CnCNet client made a recording.
//!
//! A recording closed normally lists the program's loaded modules in its
//! statistics. The client also writes the SHA-1 of its files into the
//! settings, which a recording cut off by a crash still has.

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

use super::{RecordingError, Result};
use crate::rules::cncnet_client::CncnetClient;
use crate::rules::ini_parser::IniFile;
use crate::util::read_helpers::{read_u16_le, read_u32_le};

const DAMAGED: RecordingError = RecordingError::Damaged("module list");
const MAX_MODULES: u32 = 4096;
const MAX_FILES: usize = 4096;

pub(super) fn identify(statistics: Option<&[u8]>, settings: &IniFile) -> Result<CncnetClient> {
    let unknown = |library: String| {
        let main = settings.section_or_empty("Settings");
        let version = main.read_string("GamePackageVersion", "no version", 64);
        RecordingError::UnknownClient(format!("{version}, {library}"))
    };
    // A library missing from either table is a new client, whatever the other
    // one says.
    let module = match statistics {
        Some(statistics) => spawner_module(statistics)?,
        None => None,
    }
    .map(|(size, stamp)| {
        CncnetClient::from_module(size, stamp)
            .ok_or_else(|| unknown(format!("library size {size}, link time {stamp}")))
    })
    .transpose()?;
    let file = spawner_sha1(settings)
        .map(|sha1| {
            CncnetClient::from_sha1(&sha1)
                .ok_or_else(|| unknown(format!("library SHA-1 {sha1:.40}")))
        })
        .transpose()?;
    match (module, file) {
        (Some(module), Some(file)) if module != file => Err(RecordingError::ConflictingClient),
        (Some(client), _) | (None, Some(client)) => Ok(client),
        // The version text alone proves no library.
        (None, None) => Err(RecordingError::MissingClient),
    }
}

/// `[ReplayFileHashes]` numbers its entries from 0, each `file|sha1`.
pub(super) fn files(settings: &IniFile) -> impl Iterator<Item = (String, String)> {
    let files = settings.section_or_empty("ReplayFileHashes");
    (0..MAX_FILES)
        .map(|index| index.to_string())
        .take_while(|key| files.is_present(key))
        .filter_map(|key| {
            let entry = files.read_string(&key, "", 512);
            let (name, sha1) = entry.rsplit_once('|')?;
            Some((name.to_owned(), sha1.to_owned()))
        })
}

fn spawner_sha1(settings: &IniFile) -> Option<String> {
    files(settings)
        .find(|(name, _)| name.eq_ignore_ascii_case(CncnetClient::SPAWNER))
        .map(|(_, sha1)| sha1)
}

/// The statistics are tagged chunks: a four-letter tag, a length and that many
/// bytes. Tags other than `MODS` are not needed to play a match.
fn spawner_module(mut statistics: &[u8]) -> Result<Option<(u32, u32)>> {
    let mut found = None;
    while !statistics.is_empty() {
        let tag = statistics.get(..4).ok_or(DAMAGED)?;
        let len = read_u32_le(statistics, 4).ok_or(DAMAGED)? as usize;
        let body = statistics.get(8..).ok_or(DAMAGED)?;
        let (chunk, rest) = body.split_at_checked(len).ok_or(DAMAGED)?;
        if tag == b"MODS" {
            for (size, stamp) in spawner_modules(chunk)? {
                if found.replace((size, stamp)).is_some() {
                    return Err(DAMAGED);
                }
            }
        }
        statistics = rest;
    }
    Ok(found)
}

/// A count, then per module its base address, image size, link time and its
/// file name in UTF-16, after the name's length.
fn spawner_modules(chunk: &[u8]) -> Result<Vec<(u32, u32)>> {
    let count = read_u32_le(chunk, 0).ok_or(DAMAGED)?;
    if count > MAX_MODULES {
        return Err(DAMAGED);
    }
    let mut rest = chunk.get(4..).ok_or(DAMAGED)?;
    let mut found = Vec::new();
    for _ in 0..count {
        let size = read_u32_le(rest, 4).ok_or(DAMAGED)?;
        let stamp = read_u32_le(rest, 8).ok_or(DAMAGED)?;
        let units = usize::from(read_u16_le(rest, 12).ok_or(DAMAGED)?);
        let (name, next) = rest
            .get(14..)
            .and_then(|rest| rest.split_at_checked(units * 2))
            .ok_or(DAMAGED)?;
        let name: Vec<u16> = name
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .collect();
        if String::from_utf16_lossy(&name).eq_ignore_ascii_case(CncnetClient::SPAWNER) {
            found.push((size, stamp));
        }
        rest = next;
    }
    if rest.is_empty() {
        Ok(found)
    } else {
        Err(DAMAGED)
    }
}
