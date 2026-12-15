//! VERA: the Bots folder, where players keep bot modules (RFC 0001 6j).
//!
//! A bot is a `.wasm` simulation module a player seats on a computer seat.
//! The folder is the settings folder's `Bots` (`PathsConfig::bots_dir`;
//! `/bots` in the browser, which its page fills with web.rs
//! `import_bot_file`), set once at start ([`set_bots_dir`]), as the
//! downloaded maps' folder is.
//! Skirmish lists its files ([`list`]); a launch names a bot by file name
//! and SHA-256 (`skirmish_launch::BotSeat`), and the loader reads it here
//! ([`read_verified`], for `PreparedExtModules::add_launch_bots`), so a
//! game never loads bytes other than the ones the launch names.

use std::path::{Path, PathBuf};

use crate::skirmish_launch::{BotSeat, valid_bot_file_name};
use crate::util::file_system as fs;
use crate::util::sha256::sha256_hex;

/// The most bytes a bot file may hold: the module size every module has
/// (RFC 0001 15.4).
pub const MAX_BOT_BYTES: usize = 8 << 20;

static BOTS_DIR: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Sets the Bots folder. A desktop run sets it once at start; tools that
/// seat bots from elsewhere (`vera20k-play --bot`) set their own.
pub fn set_bots_dir(dir: Option<PathBuf>) {
    *BOTS_DIR
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

pub fn bots_dir() -> Option<PathBuf> {
    BOTS_DIR
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// One bot the folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotFile {
    pub file: String,
    pub sha256: String,
}

/// The bots in the Bots folder, by name (ASCII case-insensitive): every
/// file a launch may name ([`valid_bot_file_name`]) of at most
/// [`MAX_BOT_BYTES`]. Empty without the folder.
pub fn list() -> Vec<BotFile> {
    let Some(dir) = bots_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut bots: Vec<BotFile> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            if !valid_bot_file_name(&file) {
                return None;
            }
            let bytes = read_bounded(&entry.path()).ok()?;
            Some(BotFile {
                sha256: sha256_hex(&bytes),
                file,
            })
        })
        .collect();
    bots.sort_by_key(|bot| bot.file.to_ascii_lowercase());
    bots
}

/// The digest of the bot `file` in the Bots folder.
pub fn digest_of(file: &str) -> Result<String, String> {
    Ok(sha256_hex(&read_named(file)?))
}

/// The bytes of `seat`'s bot, from the Bots folder, checked against the
/// launch's digest. The error is what the player is told: which seat and
/// file, and what is wrong.
pub fn read_verified(seat: &BotSeat) -> Result<Vec<u8>, String> {
    let number = u16::from(seat.raw_slot_index) + 1;
    let bytes = read_named(&seat.file).map_err(|error| format!("bot seat {number}: {error}"))?;
    if sha256_hex(&bytes) != seat.sha256 {
        return Err(format!(
            "bot seat {number}: this game's {} differs from the match's (SHA-256 {}); \
             copy the match's file into the Bots folder",
            seat.file, seat.sha256
        ));
    }
    Ok(bytes)
}

/// Lists valid `.wasm` module file names directly inside `dir` (ASCII
/// case-insensitive sort), skipping subdirectories, invalid file names, and
/// files exceeding [`MAX_BOT_BYTES`]. Returns empty if `dir` does not exist.
pub fn list_wasm_files_in_dir(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            if !valid_bot_file_name(&file) {
                return None;
            }
            let meta = fs::metadata(&entry.path()).ok()?;
            if !meta.is_file() || meta.len() > MAX_BOT_BYTES as u64 {
                return None;
            }
            Some(file)
        })
        .collect();
    files.sort_by_key(|file| file.to_ascii_lowercase());
    files
}

/// Reads the named `.wasm` module from `dir`, checking [`valid_bot_file_name`]
/// and [`MAX_BOT_BYTES`].
pub fn read_wasm_in_dir(dir: &Path, file: &str) -> Result<Vec<u8>, String> {
    if !valid_bot_file_name(file) {
        return Err(format!("{file:?} is not a valid module file name"));
    }
    read_bounded(&dir.join(file)).map_err(|error| format!("{file} in {}: {error}", dir.display()))
}

fn read_named(file: &str) -> Result<Vec<u8>, String> {
    if !valid_bot_file_name(file) {
        return Err(format!("{file:?} is not a bot file name"));
    }
    let dir = bots_dir().ok_or_else(|| format!("{file}: this game has no Bots folder"))?;
    read_bounded(&dir.join(file)).map_err(|error| format!("{file} in {}: {error}", dir.display()))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "not found".to_owned(),
        _ => error.to_string(),
    })?;
    if !meta.is_file() {
        return Err("not a file".to_owned());
    }
    if meta.len() > MAX_BOT_BYTES as u64 {
        return Err(format!("larger than {MAX_BOT_BYTES} bytes"));
    }
    fs::read(path).map_err(|error| error.to_string())
}

#[cfg(all(test, tests_skirmish_launch))]
mod tests {
    use super::*;

    #[test]
    fn list_and_read_wasm_files_in_dir_filters_invalid_and_oversized() {
        let dir = std::env::temp_dir().join(format!(
            "vera20k-copilot-files-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested.wasm")).unwrap();
        std::fs::write(dir.join("Zeta.wasm"), b"\0asm\x01\0\0\0").unwrap();
        std::fs::write(dir.join("alpha.wasm"), b"\0asm\x01\0\0\0").unwrap();
        std::fs::write(dir.join("notes.txt"), b"ignore").unwrap();

        let listed = list_wasm_files_in_dir(&dir);
        assert_eq!(listed, vec!["alpha.wasm".to_owned(), "Zeta.wasm".to_owned()]);
        assert_eq!(
            read_wasm_in_dir(&dir, "alpha.wasm").unwrap(),
            b"\0asm\x01\0\0\0"
        );
        assert!(read_wasm_in_dir(&dir, "../alpha.wasm").is_err());
        assert!(read_wasm_in_dir(&dir, "nested.wasm").is_err());
        assert!(read_wasm_in_dir(&dir, "missing.wasm").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
