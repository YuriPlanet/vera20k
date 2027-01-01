//! The external launch (docs/en/spawn.md): what a `-SPAWN` or browser
//! launch keeps from its start to its report, and the local result of its
//! match or of an online lobby match. The launch begins, fails, observes its
//! match and runs its scripted actions through the operations here; the
//! launch report and the lobby's `finish` read them back.

use crate::app::rules_parts::RulesParts;
use crate::app::spawn_frame_cost::{FrameCost, Sample, Span};
use crate::app::spawn_screen::SpawnScreen;
use crate::util::time::Instant;

/// How an external launch ended for the local player (docs/en/spawn.md). The
/// first decided value wins: a defeat followed by EXIT stays `Lost`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalMatchResult {
    Won,
    Lost,
    /// Reserved by the contract; no current end-of-match owner decides it.
    Draw,
    Disconnected,
    Quit,
}

impl ExternalMatchResult {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Won => "won",
            Self::Lost => "lost",
            Self::Draw => "draw",
            Self::Disconnected => "disconnected",
            Self::Quit => "quit",
        }
    }

    /// The desktop process exit status for this result (docs/en/spawn.md).
    /// `Quit` keeps the 0 every completed spawn used to return.
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::Quit => 0,
            Self::Won => 10,
            Self::Lost => 11,
            Self::Draw => 12,
            Self::Disconnected => 13,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExternalLaunchMode {
    #[default]
    Single,
    Relay,
    Direct,
}

/// What an external launch observed while its match ran; reset per launch.
#[derive(Debug, Default)]
pub struct ExternalLaunchProgress {
    pub mode: ExternalLaunchMode,
    pub match_id: Option<String>,
    pub source_index: Option<usize>,
    /// A watcher's launch (docs/en/spawn.md "Watching"): no source and no
    /// result of its own.
    pub watch: bool,
    /// The launcher offers a player who quits the way back to the match
    /// (docs/en/spawn.md "Coming back").
    pub leave_keeps_place: bool,
    /// First and latest frame service with the match on screen.
    pub match_started: Option<Instant>,
    pub match_last: Option<Instant>,
    /// The last observed simulation frame (`binary_frame`).
    pub frames: u32,
    /// The spawn test switch `VERA20K_SPAWN_FRAME_COST`'s record
    /// (`spawn_frame_cost`), kept from the match's first frame on screen.
    pub frame_cost: Option<FrameCost>,
    /// The spawn test switch `VERA20K_SPAWN_SCREEN_HZ`'s screen
    /// (`spawn_screen`), from the match's first frame on screen.
    pub screen: Option<SpawnScreen>,
    /// Every opposing playing participant had left or disconnected while
    /// the local player was still in the match (see `spawn_launch::opponents_left`).
    pub opponents_left: bool,
    /// Scripted actions (docs/en/spawn.md "Scripted leave and resign") waiting
    /// to run, and which desktop test switches already fired.
    pub pending_actions: Vec<SpawnAction>,
    #[cfg_attr(
        all(target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser build runs no scripted actions")
    )]
    pub actions_fired: SpawnActionsFired,
}

/// A scripted in-match action of an external multiplayer launch
/// (docs/en/spawn.md "Scripted leave and resign"): the abort-box press a player
/// would make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnAction {
    /// Abort box Leave (with Observe offered, native DESTRUCT and EXIT); on
    /// the score screen, Continue.
    Leave,
    /// Abort box Observe: DESTRUCT the local House and keep watching.
    Resign,
}

/// Which desktop test switches already fired in this launch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpawnActionsFired {
    leave: bool,
    resign: bool,
    /// `VERA20K_SPAWN_LEAVE_AT_FRAME`'s Leave in the match, and its Continue
    /// on the score page after it.
    leave_at_frame: bool,
    leave_score: bool,
}

/// The desktop test switch `VERA20K_SPAWN_LEAVE_AT_FRAME=<frame>`
/// (tools/spawn/README.md): press Leave once the match has reached that
/// simulation frame and Continue on the score page that follows, so a
/// launch of any kind, one human against computers too, ends by itself after
/// a set stretch of the match. `frames` is the launch's last observed
/// simulation frame; `on_score` whether the score page is up.
#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    expect(dead_code, reason = "the browser build runs no test switch")
)]
fn leave_at_frame_due(
    leave_at: u32,
    frames: u32,
    on_score: bool,
    fired: &mut SpawnActionsFired,
) -> Option<SpawnAction> {
    if !fired.leave_at_frame {
        fired.leave_at_frame = frames >= leave_at;
        return fired.leave_at_frame.then_some(SpawnAction::Leave);
    }
    if on_score && !fired.leave_score {
        fired.leave_score = true;
        return Some(SpawnAction::Leave);
    }
    None
}

/// The desktop test switches `VERA20K_SPAWN_LEAVE_AFTER_SECONDS` and
/// `VERA20K_SPAWN_RESIGN_AFTER_SECONDS`: seconds after the match appears.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpawnActionTimers {
    leave: Option<std::time::Duration>,
    resign: Option<std::time::Duration>,
}

#[cfg_attr(
    all(target_arch = "wasm32", target_os = "unknown"),
    expect(dead_code, reason = "the browser build runs no scripted actions")
)]
impl SpawnActionTimers {
    /// Unset or unparsable values leave a switch off.
    pub fn from_values(leave: Option<&str>, resign: Option<&str>) -> Self {
        let seconds = |value: Option<&str>| {
            value
                .and_then(|value| value.trim().parse::<u64>().ok())
                .map(std::time::Duration::from_secs)
        };
        Self {
            leave: seconds(leave),
            resign: seconds(resign),
        }
    }

    /// The switches due at `elapsed` that have not fired yet, resign first.
    pub fn due(
        &self,
        elapsed: std::time::Duration,
        fired: &mut SpawnActionsFired,
    ) -> Vec<SpawnAction> {
        let mut due = Vec::new();
        if !fired.resign && self.resign.is_some_and(|after| elapsed >= after) {
            fired.resign = true;
            due.push(SpawnAction::Resign);
        }
        if !fired.leave && self.leave.is_some_and(|after| elapsed >= after) {
            fired.leave = true;
            due.push(SpawnAction::Leave);
        }
        due
    }
}

/// The external launch's state, and the local result of the match an
/// external launch or an online lobby match played.
#[derive(Default)]
pub struct ExternalLaunch {
    /// External offline launch: returning from the session closes the
    /// process for its client.
    external: bool,
    /// What the launch failed with, or what ended a replay run: the launch
    /// report's reason and the error the run ends on (`App::finish_run`).
    error: Option<String>,
    /// The external launch's `ExpectedRulesDigest` refused it: this game's
    /// rules parts, which the launch report names.
    rules_mismatch: Option<RulesParts>,
    /// The external launch's or online lobby match's local result, first
    /// decided wins (docs/en/spawn.md); see `App::record_match_result`.
    result: Option<ExternalMatchResult>,
    /// The decided network match's winners still in it, for the online
    /// lobby's `finish` (docs/en/lobby-protocol.md).
    winners: Option<Vec<String>>,
    /// VERA: when `result` was decided, for the online lobby's `finish`
    /// (`ended_ago`), which the score screen holds back.
    result_at: Option<Instant>,
    /// The player left the match for now, and can come back to it.
    place_kept: bool,
    /// Frames, duration and opponent departure for the launch report.
    progress: ExternalLaunchProgress,
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    rejoin: Option<crate::util::match_rejoin::LiveMatch>,
}

impl ExternalLaunch {
    /// This process runs an external launch: returning from its session
    /// closes the process for its client.
    pub fn is_external(&self) -> bool {
        self.external
    }

    /// The external launch starts (`App::start_spawn_session`) with
    /// `progress`'s mode, match and seat, and nothing observed yet.
    pub fn begin(&mut self, progress: ExternalLaunchProgress) {
        self.external = true;
        self.progress = progress;
    }

    /// Only the player process with the agreed timing can make a launch
    /// recoverable. A watcher or a game started outside the launcher cannot.
    /// True when the launcher also offers the way back to a player who quits.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn confirm_rejoin(&mut self, match_id: &str, pings: &[i32]) -> bool {
        use crate::util::match_rejoin::{DIRECTORY_ENV, LiveMatch};
        if self.progress.watch || self.progress.match_id.as_deref() != Some(match_id) {
            return false;
        }
        if let Some(dir) = std::env::var_os(DIRECTORY_ENV) {
            self.rejoin = LiveMatch::confirm(dir.into(), match_id, pings).ok();
            if self.rejoin.is_none() {
                log::warn!("Could not enable match recovery after a launcher restart");
            }
        }
        self.rejoin.is_some() && self.progress.leave_keeps_place
    }

    /// The player leaves the match for now: the launcher's record of it stays
    /// for the way back, whatever result follows.
    pub fn keep_place(&mut self) {
        self.place_kept = true;
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            self.rejoin = None;
        }
    }

    /// Whether the player left the match for now, and can come back to it.
    pub fn place_kept(&self) -> bool {
        self.place_kept
    }

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    pub fn keep_rejoin(&mut self, connected: impl FnOnce() -> bool) {
        if let Some(rejoin) = &mut self.rejoin {
            rejoin.heartbeat(connected);
        }
    }

    /// The launch fails with `text`, unless it already failed: the first
    /// failure is the one it reports (`App::fail_external_launch`).
    pub fn fail(&mut self, text: String) {
        self.error.get_or_insert(text);
    }

    /// The run ends on `text`, which replaces an earlier failure: a
    /// launch's map that cannot load, or a replay that cannot start, play
    /// or be captured.
    pub fn replace_failure(&mut self, text: String) {
        self.error = Some(text);
    }

    /// What the launch or run failed with.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The browser launch's `ExpectedRulesDigest` refused it: `parts` are
    /// this game's rules parts, which its report names. The desktop names
    /// them from `App::spawn_rules_mismatch`.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn refuse_rules(&mut self, parts: RulesParts) {
        self.rules_mismatch = Some(parts);
    }

    /// This game's rules parts when its rules refused the launch.
    pub fn rules_mismatch(&self) -> Option<&RulesParts> {
        self.rules_mismatch.as_ref()
    }

    /// Record the result `decide` reads from the running match, with its
    /// winners, unless a result already stands: the first decision wins
    /// (docs/en/spawn.md), so a later one changes nothing until
    /// [`Self::clear_result`]. `decide` runs only while none stands; its
    /// `None` records nothing.
    pub fn record_result(
        &mut self,
        decide: impl FnOnce() -> Option<(ExternalMatchResult, Option<Vec<String>>)>,
    ) {
        if self.result.is_some() {
            return;
        }
        let Some((result, winners)) = decide() else {
            return;
        };
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if result != ExternalMatchResult::Disconnected
            && let Some(rejoin) = self.rejoin.take()
        {
            rejoin.finish();
        }
        self.result = Some(result);
        self.winners = winners;
        self.result_at = Some(Instant::now());
    }

    /// An online match starts: no earlier match's result may stand for it.
    pub fn clear_result(&mut self) {
        self.result = None;
        self.winners = None;
        self.result_at = None;
        self.place_kept = false;
    }

    /// The local result of an external launch's or online lobby match's
    /// match, once it ended; the relay `finish` reports it, and launch hosts
    /// read it here.
    pub fn result(&self) -> Option<ExternalMatchResult> {
        self.result
    }

    /// The decided network match's winners still in it, for the online
    /// lobby's `finish`.
    pub fn winners(&self) -> Option<&[String]> {
        self.winners.as_deref()
    }

    /// When the match's local result was decided, for the online lobby's
    /// `finish`.
    pub fn result_at(&self) -> Option<Instant> {
        self.result_at
    }

    /// What the launch observed while its match ran.
    pub fn progress(&self) -> &ExternalLaunchProgress {
        &self.progress
    }

    /// The launch's match is on screen at simulation frame `frame`, and
    /// every opposing participant has left it (`opponents_left`) or not
    /// (`App::poll_external_launch_progress`): frames, time on screen and
    /// opponent departure for the launch report (docs/en/spawn.md).
    pub fn observe_frame(&mut self, frame: u32, opponents_left: bool) {
        let progress = &mut self.progress;
        let now = Instant::now();
        if progress.match_started.is_none() {
            log::info!("External launch: match on screen at frame {frame}");
            progress.match_started = Some(now);
            progress.frame_cost = FrameCost::requested();
            progress.screen = SpawnScreen::requested();
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            crate::web::host::status("spawn:match_started");
        }
        progress.match_last = Some(now);
        // A line every 900 frames, so a hidden launch's log shows it plays
        // (or, watching, catches up).
        if frame / 900 > progress.frames / 900 {
            log::info!("External launch: frame {frame}");
        }
        progress.frames = progress.frames.max(frame);
        if let Some(cost) = &mut progress.frame_cost {
            cost.observe_frame(frame);
        }
        if opponents_left && !progress.opponents_left {
            log::info!("External launch: every opposing participant has left the match");
            progress.opponents_left = true;
        }
    }

    /// The screen the spawn test switch `VERA20K_SPAWN_SCREEN_HZ` gives the
    /// launch's hidden window.
    pub fn screen(&mut self) -> Option<&mut SpawnScreen> {
        self.progress.screen.as_mut()
    }

    /// Start a span on the calling thread for the spawn test switch
    /// `VERA20K_SPAWN_FRAME_COST`'s record; nothing counts it without one.
    pub fn cost_span(&self) -> Span {
        crate::app::spawn_frame_cost::begin(self.progress.frame_cost.as_ref())
    }

    /// What a frame pass measured, for the spawn test switch
    /// `VERA20K_SPAWN_FRAME_COST`'s record; nothing without one.
    pub fn count_cost(&mut self, sample: Sample<'_>) {
        if let Some(cost) = &mut self.progress.frame_cost {
            cost.count(sample);
        }
    }

    /// The desktop test switch `VERA20K_SPAWN_LEAVE_AT_FRAME=<leave_at>`
    /// asks for its Leave once the match reached that frame, and for its
    /// Continue once the score page (`on_score`) follows.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn request_leave_at_frame(&mut self, leave_at: u32, on_score: bool) {
        let progress = &mut self.progress;
        if let Some(action) = leave_at_frame_due(
            leave_at,
            progress.frames,
            on_score,
            &mut progress.actions_fired,
        ) {
            log::info!(
                "Spawn test switch: requesting {action:?} at frame {}",
                progress.frames
            );
            progress.pending_actions.push(action);
        }
    }

    /// The desktop test switches `timers` ask for what is due since the
    /// match appeared.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub fn request_timed_actions(&mut self, timers: &SpawnActionTimers) {
        let progress = &mut self.progress;
        if let Some(started) = progress.match_started {
            let elapsed = started.elapsed();
            for action in timers.due(elapsed, &mut progress.actions_fired) {
                log::info!(
                    "Spawn test switch: requesting {action:?} after {elapsed:?} in the match"
                );
                progress.pending_actions.push(action);
            }
        }
    }

    /// The browser page asks for `action` (`spawn_leave()`,
    /// `spawn_resign()`).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn request_action(&mut self, action: SpawnAction) {
        self.progress.pending_actions.push(action);
    }

    /// The first scripted action waiting to run.
    pub fn next_action(&self) -> Option<SpawnAction> {
        self.progress.pending_actions.first().copied()
    }

    /// The first waiting scripted action ran.
    pub fn action_ran(&mut self) {
        self.progress.pending_actions.remove(0);
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn the_first_match_result_wins_until_cleared() {
        let mut launch = ExternalLaunch::default();
        launch.record_result(|| Some((ExternalMatchResult::Lost, Some(vec!["P1".to_owned()]))));
        let decided_at = launch.result_at();
        assert!(decided_at.is_some());
        // A defeat followed by EXIT stays lost: the later decision changes
        // neither the result, its winners nor when it was decided.
        launch.record_result(|| Some((ExternalMatchResult::Quit, None)));
        assert_eq!(launch.result(), Some(ExternalMatchResult::Lost));
        assert_eq!(launch.winners(), Some(&["P1".to_owned()][..]));
        assert_eq!(launch.result_at(), decided_at);
        // An online match starts: no earlier match's result stands for it.
        launch.clear_result();
        assert_eq!(
            (launch.result(), launch.winners(), launch.result_at()),
            (None, None, None)
        );
        launch.record_result(|| Some((ExternalMatchResult::Won, None)));
        assert_eq!(launch.result(), Some(ExternalMatchResult::Won));
    }

    /// The launcher's record of a match goes with the match that ends for its
    /// player, and stays for one they can come back to.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    #[test]
    fn a_player_who_leaves_for_now_keeps_the_launchers_record() {
        use crate::util::match_rejoin::{LiveMatch, candidate, prepare};
        use std::time::SystemTime;
        for keeps in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            prepare(dir.path(), "m", "launch").unwrap();
            let mut launch = ExternalLaunch {
                rejoin: Some(LiveMatch::confirm(dir.path().into(), "m", &[20, 30]).unwrap()),
                ..Default::default()
            };
            if keeps {
                launch.keep_place();
            }
            launch.record_result(|| Some((ExternalMatchResult::Quit, None)));
            drop(launch.rejoin.take());
            assert_eq!(launch.place_kept(), keeps);
            let record = candidate::<String>(dir.path(), SystemTime::now());
            assert_eq!(record.is_some(), keeps);
            launch.clear_result();
            assert!(!launch.place_kept(), "a new match");
        }
    }

    #[test]
    fn spawn_action_switches_are_off_by_default_and_fire_once() {
        use std::time::Duration;
        let off = SpawnActionTimers::from_values(None, None);
        let mut fired = SpawnActionsFired::default();
        assert_eq!(off, SpawnActionTimers::default());
        assert!(off.due(Duration::from_secs(10_000), &mut fired).is_empty());
        assert_eq!(
            SpawnActionTimers::from_values(Some("x"), Some("-1")),
            SpawnActionTimers::default()
        );
        let timers = SpawnActionTimers::from_values(Some(" 90 "), Some("30"));
        assert!(timers.due(Duration::from_secs(29), &mut fired).is_empty());
        assert_eq!(
            timers.due(Duration::from_secs(30), &mut fired),
            [SpawnAction::Resign]
        );
        assert!(timers.due(Duration::from_secs(31), &mut fired).is_empty());
        assert_eq!(
            timers.due(Duration::from_secs(95), &mut fired),
            [SpawnAction::Leave]
        );
        assert!(timers.due(Duration::from_secs(200), &mut fired).is_empty());
        let mut fresh = SpawnActionsFired::default();
        assert_eq!(
            timers.due(Duration::from_secs(100), &mut fresh),
            [SpawnAction::Resign, SpawnAction::Leave]
        );
    }

    #[test]
    fn leave_at_frame_leaves_the_match_once_then_the_score_page_once() {
        let mut fired = SpawnActionsFired::default();
        assert_eq!(leave_at_frame_due(900, 899, false, &mut fired), None);
        assert_eq!(
            leave_at_frame_due(900, 900, false, &mut fired),
            Some(SpawnAction::Leave)
        );
        // The match is still up while the Leave runs: nothing more to press.
        assert_eq!(leave_at_frame_due(900, 905, false, &mut fired), None);
        assert_eq!(
            leave_at_frame_due(900, 905, true, &mut fired),
            Some(SpawnAction::Leave)
        );
        assert_eq!(leave_at_frame_due(900, 905, true, &mut fired), None);
        // A score page before the frame is another match's: it stays.
        let mut early = SpawnActionsFired::default();
        assert_eq!(leave_at_frame_due(900, 10, true, &mut early), None);
    }
}
