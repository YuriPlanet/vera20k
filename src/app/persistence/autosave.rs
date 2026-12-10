//! VERA's opt-in autosave (`[VERA] AutosaveMinutes=`, off by default; gamemd
//! has none). In a campaign or skirmish match, once that many minutes passed
//! since the match started or was last saved and the game has advanced, the
//! match is written to `autosave.sav` in the saves folder, replacing the
//! previous autosave through the repository's staged rename. The Load page
//! lists it like any save. Network matches are left alone.

use crate::util::time::{Duration, Instant};

pub(crate) const FILE_NAME: &str = crate::sim::snapshot::repository::AUTOSAVE_FILE_NAME;

/// The autosave schedule, held by `PersistenceState`.
#[derive(Debug, Default)]
pub(crate) struct Autosave {
    /// When the running match was first seen or last saved.
    since: Option<Instant>,
    /// The frame of the last save: a match that stands still is not saved again.
    frame: Option<u32>,
}

impl Autosave {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn should_save(
        &mut self,
        now: Instant,
        minutes: u8,
        single_player: bool,
        frame: Option<u32>,
    ) -> bool {
        let since = *self.since.get_or_insert(now);
        is_due(minutes, now.duration_since(since), single_player, frame, self.frame)
    }

    pub(crate) fn mark_saved(&mut self, now: Instant, frame: Option<u32>) {
        self.since = Some(now);
        self.frame = frame;
    }
}

/// Whether an offline match that ran `elapsed` since its last save is saved
/// now: the option is on, the time is up and the game advanced.
fn is_due(
    minutes: u8,
    elapsed: Duration,
    single_player: bool,
    frame: Option<u32>,
    saved_frame: Option<u32>,
) -> bool {
    minutes > 0
        && single_player
        && elapsed >= Duration::from_secs(u64::from(minutes) * 60)
        && frame.is_some_and(|frame| frame > 0)
        && frame != saved_frame
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    const FIVE: Duration = Duration::from_secs(300);

    #[test]
    fn off_by_default_and_in_network_matches() {
        assert!(!is_due(0, FIVE, true, Some(900), None));
        assert!(!is_due(5, FIVE, false, Some(900), None));
        assert!(is_due(5, FIVE, true, Some(900), None));
    }

    #[test]
    fn waits_for_the_interval_and_a_new_frame() {
        assert!(!is_due(
            5,
            FIVE - Duration::from_secs(1),
            true,
            Some(900),
            None
        ));
        assert!(!is_due(5, FIVE, true, Some(900), Some(900)));
        assert!(is_due(5, FIVE, true, Some(901), Some(900)));
    }
}
