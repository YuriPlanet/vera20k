//! The desktop launcher's one unfinished game. The launcher owns the opaque
//! launch data. Only the game knows when timing is final and play is live.
//! The game's file lock dies with the process, even across a power loss.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A private local folder supplied only to the spawned player process.
pub const DIRECTORY_ENV: &str = "VERA20K_REJOIN_DIRECTORY";
const FILE_NAME: &str = "match-v1.json";
const LOCK_NAME: &str = "match-v1.lock";
const SIGNED_OUT: &str = "signed-out";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const WINDOW: Duration = Duration::from_secs(600);

/// Never log this or pass it to the web view. The launch data includes the
/// player's current session, which a fresh sign-in would replace.
#[derive(Serialize, Deserialize)]
pub struct Record<T> {
    pub match_id: String,
    pub launch: T,
    pub pings: Vec<u32>,
}

/// Every reader and writer locks the same empty file. Windows can reject
/// replacement of a record that is still open. Keep the lock across the
/// replacement and leave its file in place so contenders share one lock.
fn lock(dir: &Path) -> io::Result<File> {
    let metadata = dir.symlink_metadata()?;
    if !metadata.is_dir() || super::file_system::is_link(&metadata) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let path = dir.join(LOCK_NAME);
    let file = match File::create_new(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            super::file_system::regular_file(&path)?
        }
        Err(e) => return Err(e),
    };
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

fn read<T: DeserializeOwned>(file: &File) -> io::Result<Record<T>> {
    if file.metadata()?.len() > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// The caller holds the directory's recovery lock until publication completes.
fn publish(dir: &Path, record: &Record<impl Serialize>) -> io::Result<File> {
    let bytes = serde_json::to_vec(record)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut stage = tempfile::NamedTempFile::new_in(dir)?;
    stage.write_all(&bytes)?;
    stage.as_file().sync_all()?;
    Ok(stage.persist(dir.join(FILE_NAME))?)
}

pub fn prepare(dir: &Path, match_id: &str, launch: impl Serialize) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir)?;
    let _lock = lock(dir)?;
    match super::file_system::regular_file(&dir.join(FILE_NAME)) {
        Ok(file) => drop(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    publish(
        dir,
        &Record {
            match_id: match_id.to_owned(),
            launch,
            pings: Vec::new(),
        },
    )?;
    // Only preparing a new match under the launcher's session lock can
    // enable recovery again. A running game never clears this marker.
    super::file_system::remove_regular_file(dir.join(SIGNED_OUT))?;
    Ok(())
}

/// Explicit sign-out must survive a crash even when the game has the
/// exclusive lock or is replacing the record as timing arrives.
pub fn sign_out(dir: &Path) -> io::Result<()> {
    if !dir.join(FILE_NAME).try_exists()? {
        return Ok(());
    }
    super::file_system::write_regular_atomic(dir.join(SIGNED_OUT), b"")?;
    if let Ok(_lock) = lock(dir) {
        super::file_system::remove_regular_file(dir.join(FILE_NAME))?;
    }
    Ok(())
}

/// A lookup never renews the window. Only an admitted game may do that.
pub fn candidate<T: DeserializeOwned>(
    dir: &Path,
    now: SystemTime,
) -> Option<(Record<T>, SystemTime)> {
    let _lock = lock(dir).ok()?;
    let file = super::file_system::regular_file(&dir.join(FILE_NAME)).ok()?;
    let heard = file.metadata().ok()?.modified().ok()?;
    let expires = heard.checked_add(WINDOW)?;
    if now < heard || now >= expires || dir.join(SIGNED_OUT).try_exists().ok()? {
        drop(file);
        let _ = fs::remove_file(dir.join(FILE_NAME));
        return None;
    }
    let Ok(record) = read(&file) else {
        drop(file);
        let _ = fs::remove_file(dir.join(FILE_NAME));
        return None;
    };
    if record.pings.is_empty() {
        return None;
    }
    Some((record, expires))
}

pub fn forget(dir: &Path, match_id: &str) {
    if let Ok(_lock) = lock(dir)
        && let Ok(file) = super::file_system::regular_file(&dir.join(FILE_NAME))
        && read::<serde::de::IgnoredAny>(&file).is_ok_and(|record| record.match_id == match_id)
    {
        drop(file);
        let _ = fs::remove_file(dir.join(FILE_NAME));
    }
}

pub struct LiveMatch {
    dir: PathBuf,
    file: File,
    _lock: File,
    last_write: Instant,
}

impl LiveMatch {
    pub fn confirm(dir: PathBuf, match_id: &str, pings: &[i32]) -> io::Result<Self> {
        let lock = lock(&dir)?;
        let previous = super::file_system::regular_file(&dir.join(FILE_NAME))?;
        let mut record: Record<serde_json::Value> = read(&previous)?;
        drop(previous);
        if record.match_id != match_id
            || pings.is_empty()
            || !pings.iter().all(|p| (0..=30000).contains(p))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let confirmed: Vec<_> = pings.iter().map(|&p| p as u32).collect();
        if !record.pings.is_empty() && record.pings != confirmed {
            return Err(io::ErrorKind::InvalidData.into());
        }
        record.pings = confirmed;
        let file = publish(&dir, &record)?;
        Ok(Self {
            dir,
            file,
            _lock: lock,
            last_write: Instant::now(),
        })
    }

    /// One metadata update per second, even in a paused game. A stalled
    /// connection cannot keep extending the recovery window.
    pub fn heartbeat(&mut self, connected: impl FnOnce() -> bool) {
        if self.last_write.elapsed() >= Duration::from_secs(1) {
            self.last_write = Instant::now();
            if connected() {
                let _ = self.file.set_modified(SystemTime::now());
            }
        }
    }

    pub fn finish(self) {
        drop(self.file);
        let _ = fs::remove_file(self.dir.join(FILE_NAME));
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn replacing_the_record_keeps_one_exclusive_lock_until_exit() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        prepare(dir, "abandoned", "first").unwrap();
        prepare(dir, "playing", "second").unwrap();
        let game = LiveMatch::confirm(dir.to_owned(), "playing", &[4, 8]).unwrap();
        assert!(lock(dir).is_err());
        assert!(candidate::<String>(dir, SystemTime::now()).is_none());
        assert!(prepare(dir, "other", "third").is_err());
        drop(game);
        let (record, _) = candidate::<String>(dir, SystemTime::now()).unwrap();
        assert_eq!(record.launch, "second");
        assert_eq!(record.pings, [4, 8]);
        LiveMatch::confirm(dir.to_owned(), "playing", &[4, 8])
            .unwrap()
            .finish();
        assert!(lock(dir).is_ok());
        assert!(!dir.join(FILE_NAME).exists());
    }

    #[test]
    fn restart_uses_confirmed_timing_and_last_contact_even_after_a_long_game() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("rejoin");
        let lookup = |now| candidate::<String>(&dir, now);
        prepare(&dir, "one", "launch").unwrap();
        assert!(lookup(SystemTime::now()).is_none());
        assert!(LiveMatch::confirm(dir.clone(), "other", &[11, 28]).is_err());
        let mut game = LiveMatch::confirm(dir.clone(), "one", &[11, 28]).unwrap();
        assert!(lookup(SystemTime::now()).is_none());
        assert!(prepare(&dir, "other", "launch").is_err());
        forget(&dir, "one");
        game.file
            .set_modified(SystemTime::now() - 3 * WINDOW)
            .unwrap();
        game.last_write -= Duration::from_secs(2);
        game.heartbeat(|| true);
        let heard = game.file.metadata().unwrap().modified().unwrap();
        game.last_write -= Duration::from_secs(2);
        game.heartbeat(|| false);
        drop(game);
        let (record, expires) = lookup(heard + WINDOW - Duration::from_millis(1)).unwrap();
        assert_eq!(record.pings, [11, 28]);
        assert_eq!(record.launch, "launch");
        assert_eq!(expires, heard + WINDOW);
        assert!(lookup(expires).is_none());
        assert!(!dir.join(FILE_NAME).exists());
    }

    #[test]
    fn sign_out_revokes_pending_and_live_games_without_waiting_for_the_game_lock() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        prepare(dir, "loading", "first").unwrap();
        sign_out(dir).unwrap();
        assert!(LiveMatch::confirm(dir.to_owned(), "loading", &[0]).is_err());
        prepare(dir, "playing", "second").unwrap();
        let game = LiveMatch::confirm(dir.to_owned(), "playing", &[0]).unwrap();
        sign_out(dir).unwrap();
        drop(game);
        assert!(candidate::<String>(dir, SystemTime::now()).is_none());
        assert!(!dir.join(FILE_NAME).exists());
        prepare(dir, "next", "third").unwrap();
        drop(LiveMatch::confirm(dir.to_owned(), "next", &[0]).unwrap());
        assert!(candidate::<String>(dir, SystemTime::now()).is_some());
    }

    #[test]
    fn finish_or_discard_only_removes_its_own_private_record() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("rejoin");
        prepare(&dir, "one", 42).unwrap();
        let game = LiveMatch::confirm(dir.clone(), "one", &[0]).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o077, 0);
            assert_eq!(
                game.file.metadata().unwrap().permissions().mode() & 0o077,
                0
            );
        }
        drop(game);
        forget(&dir, "other");
        assert!(LiveMatch::confirm(dir.clone(), "one", &[7]).is_err());
        LiveMatch::confirm(dir.clone(), "one", &[0])
            .unwrap()
            .finish();
        assert!(!dir.join(FILE_NAME).exists());
        prepare(&dir, "two", 43).unwrap();
        forget(&dir, "two");
        assert!(!dir.join(FILE_NAME).exists());
    }
}
