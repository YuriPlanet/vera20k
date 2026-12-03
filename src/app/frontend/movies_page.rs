//! The Movies & Credits page's state: the movie list `0x129` with the row it
//! retains, and the Show_Credits roll. The page's dialogs and steps are in
//! `app/shell_movies_credits.rs`; its full-screen clips play in
//! `fullscreen_movie::MoviePlayer`.

use crate::app::frontend::credits_roll::{CreditsInput, CreditsRollSession, CreditsViewport};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::ui::movies_credits_shell::{MovieEntry, MovieListState, retained_movie_row};

/// Movies & Credits' children: movie list `0x129` with the row it retains,
/// and the Show_Credits roll.
pub(crate) struct MoviesPage {
    /// Movie list `0x129` instance while `ShellRoute::MovieList` is shown.
    list: Option<MovieListState>,
    /// `DAT_00825C80`: the list row last played, retained for the process
    /// (initially -1) and reapplied when `0x129` is recreated.
    selection: i32,
    /// Show_Credits session.
    credits: Option<CreditsRollSession>,
}

impl Default for MoviesPage {
    fn default() -> Self {
        Self {
            list: None,
            selection: -1,
            credits: None,
        }
    }
}

impl MoviesPage {
    /// The movie list's rows while it shows.
    pub(crate) fn list(&self) -> Option<&MovieListState> {
        self.list.as_ref()
    }

    /// Show_Credits runs.
    pub(crate) fn credits_rolling(&self) -> bool {
        self.credits.is_some()
    }

    /// Queue one keyboard/mouse event for the credits loop.
    pub(crate) fn credits_input(&mut self, input: CreditsInput) {
        if let Some(session) = self.credits.as_mut() {
            session.roll.push_input(input);
        }
    }

    /// The roll's text for this frame. While the window is inactive nothing
    /// is drawn (`0x004C3D8A`, `0x004C46AA`): the last frame drawn stays up.
    pub(crate) fn credits_text(
        &mut self,
        font: &BitFont,
        viewport: CreditsViewport,
        window_active: bool,
    ) -> Option<&[SpriteInstance]> {
        let session = self.credits.as_mut()?;
        if window_active || session.last_drawn.is_empty() {
            session.last_drawn = session.roll.instances(font, viewport);
        }
        Some(&session.last_drawn)
    }

    /// Capture only: hold the roll at frame `target` and draw it again even
    /// while the window is inactive. The frame it holds; `None` once the
    /// roll has ended.
    pub(crate) fn hold_credits_for_capture(&mut self, target: u64) -> Option<u64> {
        let session = self.credits.as_mut()?;
        session.roll.hold_at_frame_for_capture(target);
        session.last_drawn.clear();
        Some(session.roll.frame())
    }

    /// The open list's row count and the retained row it selects.
    pub(crate) fn list_rows(&self) -> Option<(usize, Option<usize>)> {
        let rows = self.list.as_ref()?;
        Some((rows.len(), retained_movie_row(rows, self.selection)))
    }

    /// Movie list `0x129` shows `rows`.
    pub(crate) fn open_list(&mut self, rows: MovieListState) {
        self.list = Some(rows);
    }

    /// The movie list goes with its dialog.
    pub(crate) fn close_list(&mut self) {
        self.list = None;
    }

    /// Play Movie saves the list's selection `selected` and names its row's
    /// movie; nothing while the list is closed.
    pub(crate) fn play_selected(&mut self, selected: Option<usize>) -> Option<MovieEntry> {
        let rows = self.list.as_ref()?;
        self.selection = selected.map_or(-1, |row| row as i32);
        selected.and_then(|row| rows.get(row).copied())
    }

    /// Show_Credits runs `session` until it ends.
    pub(crate) fn start_credits(&mut self, session: CreditsRollSession) {
        self.credits = Some(session);
    }

    /// Advance the roll to wall-clock bucket `now_bucket`: whether it has
    /// ended.
    pub(crate) fn advance_credits(&mut self, now_bucket: u64) -> bool {
        let Some(session) = self.credits.as_mut() else {
            return false;
        };
        session.roll.advance(now_bucket);
        session.roll.finished()
    }

    /// End the roll: the session, with the ScoreVolume it saved and its
    /// return.
    pub(crate) fn finish_credits(&mut self) -> Option<CreditsRollSession> {
        self.credits.take()
    }
}
