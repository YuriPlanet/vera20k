//! What became of an online match this game went away from.
//!
//! A game tells the lobby with its `finish` that it is done with its online
//! match. One that crashes, is closed or is killed first never says so. A game
//! in an online match therefore keeps a small note beside VERA.INI,
//! `OnlineMatches/<match id>.txt`: its lobby, what that knows its session by,
//! then one word for each thing that happens to it. The lobby's answer to that
//! `finish` deletes the note. The next game here that reaches the lobby tells
//! it from the notes left behind how those matches ended, in these fixed words
//! alone (`match_exit`, docs/en/lobby-protocol.md).
//!
//! A running game holds a lock on its note, which the system drops with the
//! process, so no other game takes its match for one left behind. All of this
//! does nothing until [`keep_in`] names a folder, which a browser game and a
//! test never do.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, SystemTime};

const FOLDER: &str = "OnlineMatches";
const HEADER: &str = "# The online match VERA20k is in. The game deletes this file itself.\n";
/// The lobby knows a match's silent players for as long.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// The lobby takes twelve `match_exit` a minute.
const TOLD_AT_ONCE: usize = 8;
const MAX_BYTES: u64 = 64 * 1024;

/// How far a match got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The lobby has not begun it yet.
    Start,
    /// It loads, or waits for the others to.
    Load,
    Play,
    /// It is over for this player: the game shows the score, or the lobby has
    /// yet to take its `finish`.
    Over,
}

impl Stage {
    pub const ALL: [Self; 4] = [Self::Start, Self::Load, Self::Play, Self::Over];

    pub fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Load => "load",
            Self::Play => "play",
            Self::Over => "over",
        }
    }
}

/// How the game went away from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Crashed,
    Closed,
    /// It went to the background, as on a phone, and never came back.
    Background,
    GraphicsLost,
    /// Its lobby session ended first, as after a long break in the connection.
    SignedOut,
    /// Without a word: it was killed, the device went off, or what it runs on
    /// crashed, such as a graphics driver.
    Stopped,
}

impl Ended {
    pub const ALL: [Self; 6] = [
        Self::Crashed,
        Self::Closed,
        Self::Background,
        Self::GraphicsLost,
        Self::SignedOut,
        Self::Stopped,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::Crashed => "crashed",
            Self::Closed => "closed",
            Self::Background => "background",
            Self::GraphicsLost => "graphics_lost",
            Self::SignedOut => "signed_out",
            Self::Stopped => "stopped",
        }
    }
}

/// This player's seat in an online match.
#[derive(Clone, Copy, Debug)]
pub struct Seat<'a> {
    /// The address of the match's lobby. No other hears of it.
    pub lobby: &'a str,
    pub match_id: &'a str,
    /// What the lobby knows the player's session by. No one else can tell it,
    /// so nobody speaks for another player.
    pub session_id: &'a str,
    pub stage: Stage,
}

/// A match that a game went away from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub lobby: String,
    pub match_id: String,
    pub session_id: String,
    pub ended: Ended,
    pub during: Stage,
}

/// One per process: the panic hook has no owner in reach.
static NOTES: Mutex<Option<Notes>> = Mutex::new(None);

fn notes() -> MutexGuard<'static, Option<Notes>> {
    NOTES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_note(change: impl FnOnce(&mut Note)) {
    if let Some(note) = notes().as_mut().and_then(|notes| notes.current.as_mut()) {
        change(note);
    }
}

/// Keep the notes beside this launch's VERA.INI.
pub fn keep_in(settings_dir: &Path) {
    notes().get_or_insert_with(|| Notes::new(settings_dir.join(FOLDER)));
}

/// The online match this player is in now, if any. Said again and again: only
/// what changed is written.
pub fn follow(seat: Option<Seat<'_>>) {
    if let Some(notes) = notes().as_mut() {
        notes.follow(seat);
    }
}

/// The match is being played.
pub fn playing() {
    with_note(|note| note.reach(Stage::Play));
}

/// The player looks at the score, once the match was played.
pub fn over() {
    with_note(|note| {
        if note.stage == Stage::Play {
            note.reach(Stage::Over);
        }
    });
}

/// The game goes away from the match this way, unless it goes on after all.
/// Waits for nothing: the panic hook says it too, on a thread that may hold
/// the notes. A worker's panic is said again once it ends the game, which can
/// have gone on for a moment.
pub fn leaving(ended: Ended) {
    let mut notes = match NOTES.try_lock() {
        Ok(notes) => notes,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    if let Some(notes) = notes.as_mut() {
        notes.leave(ended);
    }
}

/// The game is in the foreground again.
pub fn came_back() {
    if let Some(notes) = notes().as_mut() {
        notes.come_back();
    }
}

/// This game's lobby session ended with the match in it, so no `finish` can
/// follow. The note stays, for the next session to tell.
pub fn signed_out() {
    if let Some(notes) = notes().as_mut() {
        notes.sign_out();
    }
}

/// The matches of this lobby that games here went away from, the newest first.
/// Each stays until it is [`told`] or too old.
pub fn left_behind(lobby: &str) -> Vec<Exit> {
    notes()
        .as_ref()
        .map_or_else(Vec::new, |notes| notes.left_behind(lobby))
}

/// The lobby has heard of this match's end, or wants no word of it.
pub fn told(match_id: &str) {
    if let Some(notes) = notes().as_mut() {
        notes.told(match_id);
    }
}

/// The note on the match this game is in.
#[derive(Debug)]
struct Note {
    match_id: String,
    /// Locked, or none where it could not be made or another game here holds
    /// it: this match goes without.
    file: Option<File>,
    stage: Stage,
    ended: Option<Ended>,
}

impl Note {
    fn set(&mut self, stage: Stage, ended: Option<Ended>) {
        if (self.stage, self.ended) == (stage, ended) {
            return;
        }
        (self.stage, self.ended) = (stage, ended);
        if let Some(file) = &mut self.file {
            let word = ended.map_or(stage.word(), Ended::word);
            let _ = file.write_all(format!("{word}\n").as_bytes());
        }
    }

    /// The match got as far as `stage`. One that goes on after a panic did
    /// not crash the game, and nothing goes on in a game that is closing or in
    /// the background.
    fn reach(&mut self, stage: Stage) {
        if matches!(self.ended, None | Some(Ended::Crashed)) {
            self.set(self.stage.max(stage), None);
        }
    }

    fn leave(&mut self, ended: Ended) {
        // What made it close is the better word.
        if ended != Ended::Closed || self.ended.is_none() {
            self.set(self.stage, Some(ended));
        }
    }

    fn come_back(&mut self) {
        if self.ended == Some(Ended::Background) {
            self.set(self.stage, None);
        }
    }
}

#[derive(Debug)]
struct Notes {
    folder: PathBuf,
    current: Option<Note>,
    /// The game is in the background, where a match can begin without it.
    background: bool,
    /// How earlier games ended in matches this one came back to, whose files
    /// are now its own.
    earlier: Vec<Exit>,
}

impl Notes {
    fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            current: None,
            background: false,
            earlier: Vec::new(),
        }
    }

    fn path(&self, match_id: &str) -> PathBuf {
        self.folder.join(format!("{match_id}.txt"))
    }

    fn follow(&mut self, seat: Option<Seat<'_>>) {
        let seat = seat.filter(|seat| {
            is_address(seat.lobby) && is_match_id(seat.match_id) && is_session_id(seat.session_id)
        });
        if let (Some(seat), Some(note)) = (&seat, &mut self.current)
            && note.match_id == seat.match_id
        {
            note.reach(seat.stage);
            return;
        }
        if let Some(note) = self.current.take()
            && let Some(file) = note.file
        {
            // Windows keeps a file that is still open.
            drop(file);
            let _ = fs::remove_file(self.path(&note.match_id));
        }
        if let Some(seat) = seat {
            let file = self
                .begin(&seat)
                .inspect_err(|error| log::warn!("No note on this online match: {error}"))
                .ok();
            let mut note = Note {
                match_id: seat.match_id.to_owned(),
                file,
                stage: seat.stage,
                ended: None,
            };
            if self.background {
                note.leave(Ended::Background);
            }
            self.current = Some(note);
        }
    }

    fn leave(&mut self, ended: Ended) {
        self.background |= ended == Ended::Background;
        if let Some(note) = &mut self.current {
            note.leave(ended);
        }
    }

    fn come_back(&mut self) {
        self.background = false;
        if let Some(note) = &mut self.current {
            note.come_back();
        }
    }

    fn sign_out(&mut self) {
        if let Some(mut note) = self.current.take()
            && note.ended.is_none()
        {
            note.set(note.stage, Some(Ended::SignedOut));
        }
    }

    fn begin(&mut self, seat: &Seat<'_>) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path(seat.match_id))?;
        file.try_lock()?;
        self.earlier.extend(read(&mut file, seat.match_id));
        file.set_len(0)?;
        file.rewind()?;
        let (lobby, session_id, stage) = (seat.lobby, seat.session_id, seat.stage.word());
        let begun = format!("{HEADER}lobby {lobby}\nsession {session_id}\n{stage}\n");
        file.write_all(begun.as_bytes())?;
        Ok(file)
    }

    fn left_behind(&self, lobby: &str) -> Vec<Exit> {
        let now = SystemTime::now();
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|name| name.to_str());
            let Some(match_id) = name
                .and_then(|name| name.strip_suffix(".txt"))
                .filter(|name| is_match_id(name))
            else {
                continue;
            };
            let Some(mut file) = unused(&path) else {
                continue;
            };
            let written = file
                .metadata()
                .and_then(|data| data.modified())
                .unwrap_or(now);
            let old = now.duration_since(written).is_ok_and(|age| age > KEPT);
            let exit = read(&mut file, match_id).filter(|_| !old);
            drop(file);
            if let Some(exit) = exit {
                found.push((written, exit));
            } else {
                let _ = fs::remove_file(&path);
            }
        }
        found.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
        let found = found.into_iter().map(|(_, exit)| exit);
        let earlier = self.earlier.iter().cloned();
        let mine = earlier.chain(found).filter(|exit| exit.lobby == lobby);
        mine.take(TOLD_AT_ONCE).collect()
    }

    fn told(&mut self, match_id: &str) {
        self.earlier.retain(|exit| exit.match_id != match_id);
        let path = self.path(match_id);
        if unused(&path).is_some() {
            let _ = fs::remove_file(path);
        }
    }
}

/// The note at `path`, unless a running game holds it.
fn unused(path: &Path) -> Option<File> {
    File::open(path).ok().filter(|file| file.try_lock().is_ok())
}

/// How the match of this note ended: its last word says.
fn read(file: &mut File, match_id: &str) -> Option<Exit> {
    let mut text = String::new();
    file.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    let (mut lobby, mut session_id, mut during, mut ended) = (None, None, None, None);
    for line in text.lines() {
        if let Some(address) = line.strip_prefix("lobby ") {
            lobby = Some(address);
        } else if let Some(id) = line.strip_prefix("session ") {
            session_id = Some(id);
        } else if let Some(stage) = Stage::ALL.into_iter().find(|stage| stage.word() == line) {
            (during, ended) = (Some(stage), None);
        } else if let Some(word) = Ended::ALL.into_iter().find(|ended| ended.word() == line) {
            ended = Some(word);
        }
    }
    Some(Exit {
        lobby: lobby?.to_owned(),
        match_id: match_id.to_owned(),
        session_id: session_id.filter(|id| is_session_id(id))?.to_owned(),
        ended: ended.unwrap_or(Ended::Stopped),
        during: during?,
    })
}

/// Whether this fits on its line.
fn is_address(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_control)
}

/// Whether this is a lobby's match id, which is safe in a file name.
fn is_match_id(text: &str) -> bool {
    text.len() == 36
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

/// Whether this is a SHA-256 in unpadded base64url.
fn is_session_id(text: &str) -> bool {
    text.len() == 43
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    const MATCH: &str = "3f0c6a52-8a61-4c0e-9d7b-2f6f5a1f0c01";
    const OTHER: &str = "3f0c6a52-8a61-4c0e-9d7b-2f6f5a1f0c02";
    const SESSION: &str = "u4-Hq0ZB9cR_2nVtYw6xKp3sLd8fJm1aGe7TiXoUyNk";
    const LOBBY: &str = "https://lobby.test";

    fn seat(match_id: &str, stage: Stage) -> Option<Seat<'_>> {
        Some(Seat {
            lobby: LOBBY,
            match_id,
            session_id: SESSION,
            stage,
        })
    }

    fn exit(match_id: &str, ended: Ended, during: Stage) -> Exit {
        Exit {
            lobby: LOBBY.to_owned(),
            match_id: match_id.to_owned(),
            session_id: SESSION.to_owned(),
            ended,
            during,
        }
    }

    /// A game that goes away without a word drops its notes as they are.
    fn game(folder: &tempfile::TempDir) -> Notes {
        Notes::new(folder.path().join(FOLDER))
    }

    fn change(notes: &mut Notes, change: impl FnOnce(&mut Note)) {
        change(notes.current.as_mut().expect("the game is in a match"));
    }

    #[test]
    fn the_next_game_reads_how_and_when_each_match_ended() {
        for during in Stage::ALL {
            for ended in Ended::ALL {
                let folder = tempfile::tempdir().unwrap();
                let mut notes = game(&folder);
                notes.follow(seat(MATCH, Stage::Start));
                notes.follow(seat(MATCH, during));
                match ended {
                    Ended::Stopped => {}
                    Ended::SignedOut => notes.sign_out(),
                    _ => change(&mut notes, |note| note.leave(ended)),
                }
                drop(notes);

                let mut next = game(&folder);
                assert_eq!(next.left_behind(LOBBY), [exit(MATCH, ended, during)]);
                // Until the lobby has heard, it stays.
                assert_eq!(next.left_behind(LOBBY).len(), 1);
                next.told(MATCH);
                assert_eq!(next.left_behind(LOBBY), []);
                assert!(!next.path(MATCH).exists());
            }
        }
    }

    #[test]
    fn a_match_that_ends_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = game(&folder);
        notes.follow(seat(MATCH, Stage::Load));
        change(&mut notes, |note| note.leave(Ended::Closed));
        // A goodbye the lobby answered in time.
        notes.follow(None);
        assert!(!notes.path(MATCH).exists());

        notes.follow(seat(MATCH, Stage::Play));
        notes.follow(seat(OTHER, Stage::Start));
        assert!(!notes.path(MATCH).exists());
        assert!(notes.path(OTHER).exists());
    }

    /// The game plays on, but no `finish` of its can reach the lobby.
    #[test]
    fn a_match_whose_session_ended_is_told_by_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = game(&folder);
        notes.follow(seat(MATCH, Stage::Play));
        notes.sign_out();
        notes.follow(None);
        let signed_out = exit(MATCH, Ended::SignedOut, Stage::Play);
        assert_eq!(notes.left_behind(LOBBY), [signed_out]);

        // A goodbye the lobby never answered: closing is what ended it.
        notes.follow(seat(OTHER, Stage::Play));
        change(&mut notes, |note| note.leave(Ended::Closed));
        notes.follow(seat(OTHER, Stage::Over));
        notes.sign_out();
        notes.told(MATCH);
        assert_eq!(
            notes.left_behind(LOBBY),
            [exit(OTHER, Ended::Closed, Stage::Play)]
        );
    }

    #[test]
    fn a_running_games_match_is_not_left_behind() {
        let folder = tempfile::tempdir().unwrap();
        let mut playing = game(&folder);
        playing.follow(seat(MATCH, Stage::Play));
        let mut second = game(&folder);
        assert_eq!(playing.left_behind(LOBBY), []);
        assert_eq!(second.left_behind(LOBBY), []);
        second.told(MATCH);
        assert!(second.path(MATCH).exists());
        // Another player on this computer is in the same match, and done first.
        second.follow(seat(MATCH, Stage::Play));
        change(&mut second, |note| note.leave(Ended::Closed));
        second.follow(None);
        assert!(second.path(MATCH).exists());
        drop(playing);
        assert_eq!(
            second.left_behind(LOBBY),
            [exit(MATCH, Ended::Stopped, Stage::Play)]
        );
    }

    #[test]
    fn only_what_ended_the_match_counts() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = game(&folder);
        // Through its own handle: Windows lets no other read a locked file.
        let told = |notes: &mut Notes| {
            let file = notes.current.as_mut().unwrap().file.as_mut().unwrap();
            file.rewind().unwrap();
            let exit = read(file, MATCH).unwrap();
            (exit.ended, exit.during)
        };
        notes.follow(seat(MATCH, Stage::Play));
        // The service knows no more than that the lobby began the match.
        notes.follow(seat(MATCH, Stage::Load));
        assert_eq!(told(&mut notes), (Ended::Stopped, Stage::Play));

        change(&mut notes, |note| note.leave(Ended::Crashed));
        assert_eq!(told(&mut notes), (Ended::Crashed, Stage::Play));
        // The game caught that panic and plays on.
        notes.follow(seat(MATCH, Stage::Load));
        assert_eq!(told(&mut notes), (Ended::Stopped, Stage::Play));

        change(&mut notes, |note| note.leave(Ended::Background));
        // The lobby's service still runs in the background.
        notes.follow(seat(MATCH, Stage::Load));
        assert_eq!(told(&mut notes), (Ended::Background, Stage::Play));
        change(&mut notes, Note::come_back);
        assert_eq!(told(&mut notes), (Ended::Stopped, Stage::Play));

        // Closing is no news once something else made the game close.
        for cause in [Ended::Crashed, Ended::Background, Ended::GraphicsLost] {
            change(&mut notes, |note| note.leave(cause));
            change(&mut notes, |note| note.leave(Ended::Closed));
            assert_eq!(told(&mut notes), (cause, Stage::Play));
        }
        let path = notes.path(MATCH);
        drop(notes);
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!(
                "{HEADER}lobby {LOBBY}\nsession {SESSION}\nplay\ncrashed\nplay\nbackground\n\
                 play\ncrashed\nbackground\ngraphics_lost\n"
            )
        );
    }

    /// A player switches apps in a room whose host then starts the match.
    #[test]
    fn a_match_can_begin_while_the_game_is_in_the_background() {
        let folder = tempfile::tempdir().unwrap();
        for back in [false, true] {
            let mut notes = game(&folder);
            notes.leave(Ended::Background);
            notes.follow(seat(MATCH, Stage::Start));
            if back {
                notes.come_back();
            }
            notes.follow(seat(MATCH, Stage::Load));
            drop(notes);
            let told = if back {
                exit(MATCH, Ended::Stopped, Stage::Load)
            } else {
                exit(MATCH, Ended::Background, Stage::Start)
            };
            assert_eq!(game(&folder).left_behind(LOBBY), [told]);
        }
        let mut notes = game(&folder);
        notes.leave(Ended::Background);
        notes.come_back();
        notes.follow(seat(OTHER, Stage::Start));
        drop(notes);
        let told = exit(OTHER, Ended::Stopped, Stage::Start);
        assert!(game(&folder).left_behind(LOBBY).contains(&told));
    }

    #[test]
    fn a_lobby_hears_of_its_own_matches_alone() {
        let folder = tempfile::tempdir().unwrap();
        for (match_id, lobby) in [(MATCH, LOBBY), (OTHER, "http://127.0.0.1:8787")] {
            let seat = seat(match_id, Stage::Play).unwrap();
            game(&folder).follow(Some(Seat { lobby, ..seat }));
        }
        let mut notes = game(&folder);
        let found = |notes: &Notes, lobby: &str| -> Vec<String> {
            let exits = notes.left_behind(lobby).into_iter();
            exits.map(|exit| exit.match_id).collect()
        };
        assert_eq!(found(&notes, LOBBY), [MATCH]);
        assert_eq!(found(&notes, "http://127.0.0.1:8787"), [OTHER]);
        assert!(found(&notes, "https://lobby.other").is_empty());
        // A player who comes back to a match does so in its lobby.
        notes.follow(seat(MATCH, Stage::Load));
        assert_eq!(found(&notes, LOBBY), [MATCH]);
        assert_eq!(found(&notes, "http://127.0.0.1:8787"), [OTHER]);
    }

    #[test]
    fn a_game_that_comes_back_to_its_match_still_tells_of_the_crash() {
        let folder = tempfile::tempdir().unwrap();
        let mut first = game(&folder);
        first.follow(seat(MATCH, Stage::Play));
        change(&mut first, |note| note.leave(Ended::Crashed));
        drop(first);

        let mut second = game(&folder);
        second.follow(seat(MATCH, Stage::Load));
        assert_eq!(
            second.left_behind(LOBBY),
            [exit(MATCH, Ended::Crashed, Stage::Play)]
        );
        second.told(MATCH);
        assert_eq!(second.left_behind(LOBBY), []);
        drop(second);
        assert_eq!(
            game(&folder).left_behind(LOBBY),
            [exit(MATCH, Ended::Stopped, Stage::Load)]
        );
    }

    #[test]
    fn old_and_damaged_notes_go_and_other_files_stay() {
        let folder = tempfile::tempdir().unwrap();
        for match_id in [MATCH, OTHER] {
            game(&folder).follow(seat(match_id, Stage::Play));
        }
        let notes = game(&folder);
        let age = |match_id: &str, age: Duration| {
            let file = OpenOptions::new().write(true).open(notes.path(match_id));
            file.unwrap().set_modified(SystemTime::now() - age).unwrap();
        };
        age(MATCH, KEPT + Duration::from_secs(60));
        age(OTHER, KEPT - Duration::from_secs(60));
        let damaged = notes.path("3f0c6a52-8a61-4c0e-9d7b-2f6f5a1f0c03");
        fs::write(&damaged, b"lobby x\nsession \0\0\nplay\n").unwrap();
        let foreign = notes.folder.join("read me.txt");
        fs::write(&foreign, b"mine").unwrap();

        assert_eq!(
            notes.left_behind(LOBBY),
            [exit(OTHER, Ended::Stopped, Stage::Play)]
        );
        assert!(!notes.path(MATCH).exists() && !damaged.exists());
        assert!(foreign.exists());
    }

    #[test]
    fn the_newest_matches_are_told_first_and_few_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let id = |index: usize| format!("3f0c6a52-8a61-4c0e-9d7b-0000000000{index:02}");
        for index in 0..TOLD_AT_ONCE + 2 {
            let mut notes = game(&folder);
            notes.follow(seat(&id(index), Stage::Play));
            let file = notes.current.unwrap().file.unwrap();
            let age = Duration::from_secs(60 * index as u64);
            file.set_modified(SystemTime::now() - age).unwrap();
        }
        let told: Vec<String> = game(&folder)
            .left_behind(LOBBY)
            .into_iter()
            .map(|exit| exit.match_id)
            .collect();
        assert_eq!(told, (0..TOLD_AT_ONCE).map(id).collect::<Vec<_>>());
    }

    /// The lobby's ids alone name a file.
    #[test]
    fn a_match_without_a_lobby_id_goes_without_a_note() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = game(&folder);
        for match_id in ["", "../../except", "match"] {
            notes.follow(seat(match_id, Stage::Play));
            assert!(notes.current.is_none());
        }
        assert!(!notes.folder.exists());
    }
}
