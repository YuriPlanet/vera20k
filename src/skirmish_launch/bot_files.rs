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

use crate::skirmish_launch::{BotSeat, ModelBinding, valid_bot_file_name, valid_model_file_name};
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

/// The most bytes a model package may hold (RFC 0003 section 2).
pub const MAX_MODEL_BYTES: usize = 32 << 20;

/// The bytes of a model package `binding` names, from the Bots folder,
/// checked against the launch's digest, as [`read_verified`] reads a bot.
pub fn read_verified_model(binding: &ModelBinding) -> Result<Vec<u8>, String> {
    let number = u16::from(binding.raw_slot_index) + 1;
    let what = format!("bot seat {number}, model {}", binding.name);
    let file = &binding.file;
    if !valid_model_file_name(file) {
        return Err(format!("{what}: {file:?} is not a model file name"));
    }
    let dir = bots_dir().ok_or_else(|| format!("{what}: this game has no Bots folder"))?;
    let bytes = read_bounded_to(&dir.join(file), MAX_MODEL_BYTES)
        .map_err(|error| format!("{what}: {file} in {}: {error}", dir.display()))?;
    if sha256_hex(&bytes) != binding.sha256 {
        return Err(format!(
            "{what}: this game's {file} differs from the match's (SHA-256 {}); \
             copy the match's file into the Bots folder",
            binding.sha256
        ));
    }
    Ok(bytes)
}

/// Lists valid `.wasm` module file names directly inside `dir` (ASCII
/// case-insensitive sort), skipping subdirectories, invalid file names, and
/// files exceeding [`MAX_BOT_BYTES`]. Returns empty if `dir` does not exist.
pub fn list_wasm_files_in_dir(dir: &Path) -> Vec<String> {
    list_wasm_files_in_dirs(&[dir.to_path_buf()])
}

/// Lists valid `.wasm` module file names across `dirs` in priority order
/// (earlier folders win on ASCII case-insensitive name collisions), sorted
/// ASCII case-insensitively. Any entry with a valid `.wasm` name in an earlier
/// folder shadows lower-priority folders even if invalid or oversized, matching
/// [`read_wasm_in_dirs`].
pub fn list_wasm_files_in_dirs(dirs: &[PathBuf]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut dir_entries: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                valid_bot_file_name(&file).then(|| (file, entry.path()))
            })
            .collect();
        dir_entries.sort_by_key(|(file, _)| file.to_ascii_lowercase());
        for (file, path) in dir_entries {
            if !seen.insert(file.to_ascii_lowercase()) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if fs::is_link(&meta) || !meta.is_file() || meta.len() > MAX_BOT_BYTES as u64 {
                continue;
            }
            files.push(file);
        }
    }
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

/// Reads the named `.wasm` module from the first folder in `dirs` where a
/// case-insensitively matching entry exists, checking [`valid_bot_file_name`],
/// rejecting symbolic links, and enforcing [`MAX_BOT_BYTES`]. Returns
/// `Ok(None)` when no folder in `dirs` contains a matching entry. An existing
/// unreadable, symlink, non-file, or oversized entry in a higher-priority
/// folder fails immediately rather than silently falling back to a
/// lower-priority folder.
pub fn try_read_wasm_in_dirs(dirs: &[PathBuf], file: &str) -> Result<Option<Vec<u8>>, String> {
    if !valid_bot_file_name(file) {
        return Err(format!("{file:?} is not a valid module file name"));
    }
    if dirs.is_empty() {
        return Err(format!("{file}: no Copilots folder configured"));
    }
    for dir in dirs {
        let Some(path) = resolve_entry_ci(dir, file)? else {
            continue;
        };
        let bytes = read_bounded(&path)
            .map_err(|error| format!("{file} in {}: {error}", dir.display()))?;
        return Ok(Some(bytes));
    }
    Ok(None)
}

/// Reads the named `.wasm` module from the first folder in `dirs` where a
/// case-insensitively matching entry exists, checking [`valid_bot_file_name`],
/// rejecting symbolic links, and enforcing [`MAX_BOT_BYTES`]. An existing
/// unreadable, symlink, non-file, or oversized entry in a higher-priority
/// folder fails immediately rather than silently falling back to a
/// lower-priority folder.
pub fn read_wasm_in_dirs(dirs: &[PathBuf], file: &str) -> Result<Vec<u8>, String> {
    if let Some(bytes) = try_read_wasm_in_dirs(dirs, file)? {
        return Ok(bytes);
    }
    let searched: Vec<String> = dirs.iter().map(|dir| dir.display().to_string()).collect();
    Err(format!("{file} in {}: not found", searched.join(", ")))
}

/// Human-friendly display name for a Co-pilot `.wasm` file name.
///
/// The bundled `autoplay_copilot.wasm` renders as `"AutoPlay"` (so the Skirmish
/// dropdown reads `"Co-pilot: AutoPlay"` without repeating `"Co-pilot"`). Any
/// other file drops its `.wasm` suffix and turns `_`/`-` separators into spaces
/// with capitalized words.
pub fn copilot_display_name(file: &str) -> String {
    let stem = file
        .len()
        .checked_sub(5)
        .filter(|&n| file.get(n..).is_some_and(|ext| ext.eq_ignore_ascii_case(".wasm")))
        .map_or(file, |n| &file[..n]);
    if stem.eq_ignore_ascii_case("autoplay_copilot") || stem.eq_ignore_ascii_case("autoplay-copilot")
    {
        return "AutoPlay".to_owned();
    }
    let words: Vec<String> = stem
        .split(|c: char| c == '_' || c == '-' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let mut out = String::with_capacity(word.len());
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
            out
        })
        .collect();
    if words.is_empty() {
        stem.to_owned()
    } else {
        words.join(" ")
    }
}

/// Human-friendly display label for `file` within `siblings`, falling back to
/// `"Name (file.wasm)"` if another distinct sibling shares the same pretty name.
pub fn copilot_display_label<S: AsRef<str>>(file: &str, siblings: &[S]) -> String {
    let pretty = copilot_display_name(file);
    let collides = siblings.iter().any(|other| {
        let other = other.as_ref();
        !other.is_empty()
            && !other.eq_ignore_ascii_case(file)
            && copilot_display_name(other).eq_ignore_ascii_case(&pretty)
    });
    if collides {
        format!("{pretty} ({file})")
    } else {
        pretty
    }
}

fn resolve_entry_ci(dir: &Path, file: &str) -> Result<Option<PathBuf>, String> {
    let direct = dir.join(file);
    match fs::symlink_metadata(&direct) {
        Ok(_) => return Ok(Some(direct)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{file} in {}: {error}", dir.display())),
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{file} in {}: {error}", dir.display())),
    };
    let mut matches: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.eq_ignore_ascii_case(file)
                .then(|| (name, entry.path()))
        })
        .collect();
    matches.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(matches.into_iter().next().map(|(_, path)| path))
}

fn read_named(file: &str) -> Result<Vec<u8>, String> {
    if !valid_bot_file_name(file) {
        return Err(format!("{file:?} is not a bot file name"));
    }
    let dir = bots_dir().ok_or_else(|| format!("{file}: this game has no Bots folder"))?;
    read_bounded(&dir.join(file)).map_err(|error| format!("{file} in {}: {error}", dir.display()))
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
    read_bounded_to(path, MAX_BOT_BYTES)
}

fn read_bounded_to(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "not found".to_owned(),
        _ => error.to_string(),
    })?;
    if fs::is_link(&meta) {
        return Err("symbolic links are not allowed".to_owned());
    }
    if !meta.is_file() {
        return Err("not a file".to_owned());
    }
    if meta.len() > limit as u64 {
        return Err(format!("larger than {limit} bytes"));
    }
    read_regular_bounded(path, limit)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn read_regular_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = fs::regular_file(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err(format!("larger than {limit} bytes"));
    }
    Ok(bytes)
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn read_regular_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err(format!("larger than {limit} bytes"));
    }
    Ok(bytes)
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

    #[test]
    fn list_and_read_wasm_in_dirs_prioritizes_earlier_dirs_and_falls_back() {
        let root = std::env::temp_dir().join(format!(
            "vera20k-copilot-dirs-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let user = root.join("user");
        let bundled = root.join("bundled");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&bundled).unwrap();

        std::fs::write(user.join("custom.wasm"), b"user-custom").unwrap();
        std::fs::write(user.join("AutoPlay_Copilot.wasm"), b"user-override").unwrap();
        std::fs::write(bundled.join("autoplay_copilot.wasm"), b"bundled-default").unwrap();
        std::fs::write(bundled.join("helper.wasm"), b"bundled-helper").unwrap();
        std::fs::create_dir_all(user.join("broken.wasm")).unwrap();
        std::fs::write(bundled.join("broken.wasm"), b"bundled-shadowed").unwrap();

        let dirs = [user.clone(), bundled.clone()];
        let listed = list_wasm_files_in_dirs(&dirs);
        // Earlier dir's casing wins on collision, invalid directory entry shadows
        // lower-priority files of the same name, and final list is sorted ASCII
        // case-insensitively.
        assert_eq!(
            listed,
            vec![
                "AutoPlay_Copilot.wasm".to_owned(),
                "custom.wasm".to_owned(),
                "helper.wasm".to_owned(),
            ]
        );
        // Exact file and case-variant lookup in user dir both win over bundled dir;
        // missing in user dir falls back to bundled dir.
        assert_eq!(
            read_wasm_in_dirs(&dirs, "custom.wasm").unwrap(),
            b"user-custom"
        );
        assert_eq!(
            read_wasm_in_dirs(&dirs, "autoplay_copilot.wasm").unwrap(),
            b"user-override"
        );
        assert_eq!(
            read_wasm_in_dirs(&dirs, "helper.wasm").unwrap(),
            b"bundled-helper"
        );
        // Existing non-file entry in higher-priority dir fails loudly instead of falling back.
        assert!(read_wasm_in_dirs(&dirs, "broken.wasm").is_err());
        assert!(read_wasm_in_dirs(&dirs, "missing.wasm").is_err());
        assert_eq!(try_read_wasm_in_dirs(&dirs, "missing.wasm").unwrap(), None);
        assert!(read_wasm_in_dirs(&[], "helper.wasm").is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn list_and_read_wasm_in_dirs_reject_symlinks() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!(
            "vera20k-copilot-symlink-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let user = root.join("user");
        let bundled = root.join("bundled");
        let outside = root.join("outside");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let target = outside.join("secret.wasm");
        std::fs::write(&target, b"\0asm\x01\0\0\0").unwrap();
        symlink(&target, user.join("linked.wasm")).unwrap();
        symlink(outside.join("dangling.wasm"), user.join("broken_link.wasm")).unwrap();
        std::fs::write(bundled.join("linked.wasm"), b"bundled-shadowed").unwrap();
        std::fs::write(user.join("regular.wasm"), b"real").unwrap();

        let dirs = [user.clone(), bundled.clone()];
        // Symlinks are omitted from listing and still shadow lower-priority dirs.
        assert_eq!(list_wasm_files_in_dirs(&dirs), vec!["regular.wasm".to_owned()]);
        // Both live and broken symlinks fail loudly instead of following or falling back.
        assert!(read_wasm_in_dirs(&dirs, "linked.wasm").is_err());
        assert!(try_read_wasm_in_dirs(&dirs, "linked.wasm").is_err());
        assert!(read_wasm_in_dirs(&dirs, "broken_link.wasm").is_err());
        assert!(try_read_wasm_in_dirs(&dirs, "broken_link.wasm").is_err());
        assert_eq!(
            try_read_wasm_in_dirs(&dirs, "regular.wasm").unwrap(),
            Some(b"real".to_vec())
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copilot_display_name_formats_bundled_and_custom_files_and_disambiguates_collisions() {
        assert_eq!(copilot_display_name("autoplay_copilot.wasm"), "AutoPlay");
        assert_eq!(copilot_display_name("AutoPlay_Copilot.WASM"), "AutoPlay");
        assert_eq!(copilot_display_name("autoplay-copilot.wasm"), "AutoPlay");
        assert_eq!(copilot_display_name("my_helper_v2.wasm"), "My Helper V2");
        assert_eq!(copilot_display_name("FastEco.wasm"), "FastEco");
        assert_eq!(copilot_display_name("tactical-AI.wasm"), "Tactical AI");
        // Non-ASCII UTF-8 strings where `len - 5` lands mid-codepoint must never panic.
        assert_eq!(copilot_display_name("日本語"), "日本語");
        assert_eq!(copilot_display_name("äbcde"), "äbcde");
        assert_eq!(copilot_display_name("中文.wasm"), "中文");
        assert_eq!(copilot_display_name(".wasm"), "");

        let unique = ["autoplay_copilot.wasm", "my_helper.wasm"];
        assert_eq!(
            copilot_display_label("autoplay_copilot.wasm", &unique),
            "AutoPlay"
        );
        assert_eq!(
            copilot_display_label("my_helper.wasm", &unique),
            "My Helper"
        );

        let autoplay_collision = ["autoplay_copilot.wasm", "autoplay.wasm"];
        assert_eq!(
            copilot_display_label("autoplay_copilot.wasm", &autoplay_collision),
            "AutoPlay (autoplay_copilot.wasm)"
        );
        assert_eq!(
            copilot_display_label("autoplay.wasm", &autoplay_collision),
            "Autoplay (autoplay.wasm)"
        );

        let colliding = ["my_helper.wasm", "my-helper.wasm"];
        assert_eq!(
            copilot_display_label("my_helper.wasm", &colliding),
            "My Helper (my_helper.wasm)"
        );
        assert_eq!(
            copilot_display_label("my-helper.wasm", &colliding),
            "My Helper (my-helper.wasm)"
        );
    }
}
