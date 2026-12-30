//! The admitted playing sources release each authored presentation boundary.
//! Media readiness is local. Simulation receives only ordered scenario
//! services at the completed tick, so playback needs neither peers nor media.
//!
//! Each game tells the others when its own part of a hold is over, and one of
//! them (`session::CampaignQuorum`: the host, or who stands in for one nobody
//! waits for) tells all to go on. When a game leaves a hold changes only how
//! long its world stands still at that tick, never the world: so a player who
//! dropped out need not be waited for, and one who comes back passes the
//! holds the others are done with.
//!
//! Pure `Layer::Match` state machine; the `Layer::Entry` frame driver lives in
//! `super::narrative_driver`.

use std::collections::{BTreeMap, VecDeque};

use crate::map::basic::BasicSection;
use crate::net::global::GlobalBatch;
use crate::net::lan_messages::extended_setup::campaign::Signal;
use crate::rules::process_owner::NativeRulesProcessOwner;

/// A game waits this long once its own part of a hold is over. A player who is
/// there but never gets here, or whose clip is stuck, cannot keep the others
/// forever: they then go on.
pub const HOLD_TIMEOUT_MS: u64 = 180_000;
/// A ready game says so again this often while it waits, and a player who is
/// back is told again how far the others are until the word has arrived. A
/// reliable message is given up after ten seconds, so one sent while its
/// receiver was cut off, or to a player who no longer decides, would
/// otherwise be lost for good.
const REPEAT_MS: u64 = 3_000;
/// The game that tells the others to go on leaves its own hold, and lets the
/// relay's clock run on, once they have its word, or after this long: a
/// player can drop out right then, and one who missed the word asks again.
const RELEASE_DELIVERY_MS: u64 = 3_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    pub boundary: u64,
    pub tick: u64,
}

pub struct Barrier {
    pub point: Point,
    pub movie_pause: bool,
    pub timed: bool,
    /// Since when this game's own part has been over.
    ready_ms: Option<u64>,
    ready_sent_ms: Option<u64>,
    /// The word this game gave the others to go on, and when.
    released: Option<(GlobalBatch, u64)>,
}

/// What a game at a hold knows this pass.
pub struct HoldNow<'a> {
    pub local: usize,
    /// The players waited for, this game's own among them.
    pub awaited: &'a [usize],
    /// This game decides for all.
    pub leads: bool,
    /// This game's own clips and timed pause are over.
    pub ready: bool,
    /// A chrono effect still runs. It changes the world a step at a time, so
    /// every game runs it to its end, whatever the others do.
    pub chrono: bool,
    pub delivered: bool,
    pub wall_ms: u64,
}

/// What it does about its hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HoldStep {
    Wait,
    /// Tell the others that this game's own part is over.
    TellReady(Point),
    /// Tell the others to go on.
    TellRelease(Point),
    /// Leave the hold, cutting short what still plays.
    Pass,
}

#[derive(Clone, Copy)]
pub enum Clip {
    Fullscreen(i32),
    Radar(i32),
}

#[derive(Default)]
pub struct NarrativeSync {
    clips: VecDeque<Clip>,
    radar_playing: bool,
    barrier: Option<Barrier>,
    /// The last hold this game passed.
    completed: Point,
    /// Each player's last word, which can be about a hold still ahead here.
    ready: BTreeMap<usize, Point>,
    /// The furthest hold the others were told to leave.
    release: Option<Point>,
    /// The players this game stopped waiting for, and the word each was sent
    /// since they are back (`returned`).
    absent: BTreeMap<usize, Option<(GlobalBatch, u64)>>,
    last_chrono_step: Option<u32>,
    opening_queued: bool,
}

impl NarrativeSync {
    pub fn owns_fullscreen(&self, returning_to_scenario: bool) -> bool {
        self.barrier.is_some() && returning_to_scenario
    }

    fn record_ready(&mut self, source: usize, point: Point) {
        if point.boundary > self.completed.boundary
            && self
                .ready
                .get(&source)
                .is_none_or(|known| point.boundary >= known.boundary)
        {
            self.ready.insert(source, point);
        }
    }

    fn all_ready(&self, point: Point, awaited: &[usize]) -> bool {
        awaited
            .iter()
            .all(|source| self.ready.get(source) == Some(&point))
    }

    /// This game comes to a hold the others were already told to leave.
    pub fn at_released_hold(&self) -> bool {
        self.barrier
            .as_ref()
            .is_some_and(|barrier| self.is_released(barrier.point))
    }

    /// The others were told to leave the hold at `point`, or one after it.
    fn is_released(&self, point: Point) -> bool {
        self.release
            .is_some_and(|release| release == point || release.boundary > point.boundary)
    }

    pub fn step(&mut self, now: &HoldNow<'_>) -> HoldStep {
        let Some(barrier) = &mut self.barrier else {
            return HoldStep::Wait;
        };
        if now.chrono {
            return HoldStep::Wait;
        }
        if now.ready {
            barrier.ready_ms.get_or_insert(now.wall_ms);
        }
        let since = |at_ms: Option<u64>| at_ms.map(|at_ms| now.wall_ms.saturating_sub(at_ms));
        let point = barrier.point;
        let waited = since(barrier.ready_ms);
        let told_ready = since(barrier.ready_sent_ms);
        let told_release = since(barrier.released.map(|(_, at_ms)| at_ms));
        if now.ready {
            self.record_ready(now.local, point);
        }
        // Released while its own part still plays, this game is one the
        // others went on without.
        if self.is_released(point) {
            return HoldStep::Pass;
        }
        if let Some(told) = told_release {
            return if now.delivered || told >= RELEASE_DELIVERY_MS {
                HoldStep::Pass
            } else {
                HoldStep::Wait
            };
        }
        let Some(waited) = waited else {
            return HoldStep::Wait;
        };
        if waited >= HOLD_TIMEOUT_MS + RELEASE_DELIVERY_MS {
            // Not even the word to go on could be sent.
            return HoldStep::Pass;
        }
        if waited >= HOLD_TIMEOUT_MS || (now.leads && self.all_ready(point, now.awaited)) {
            return HoldStep::TellRelease(point);
        }
        if told_ready.is_none_or(|told| told >= REPEAT_MS) {
            return HoldStep::TellReady(point);
        }
        HoldStep::Wait
    }

    /// What `step` asked to tell the others is on its way.
    pub fn confirm_sent(&mut self, step: HoldStep, batch: GlobalBatch, wall_ms: u64) {
        let Some(barrier) = &mut self.barrier else {
            return;
        };
        match step {
            HoldStep::TellReady(_) => barrier.ready_sent_ms = Some(wall_ms),
            HoldStep::TellRelease(_) => barrier.released = Some((batch, wall_ms)),
            HoldStep::Wait | HoldStep::Pass => {}
        }
    }

    /// The word this game gave the others, for the transport to follow.
    pub fn release_batch(&self) -> Option<GlobalBatch> {
        self.barrier.as_ref()?.released.map(|(batch, _)| batch)
    }

    /// The last hold that is over: passed here, or one this game leaves as
    /// soon as the others have its word.
    fn over(&self) -> Point {
        match &self.barrier {
            Some(barrier) if barrier.released.is_some() => barrier.point,
            _ => self.completed,
        }
    }

    /// The word to leave the last hold that is over, for a player still at it
    /// or before.
    pub fn go_on(&self) -> Option<Signal> {
        let Point { boundary, tick } = self.over();
        (boundary > 0).then_some(Signal::NarrativeRelease { boundary, tick })
    }

    /// Whom to tell now to `go_on`: the players this game had stopped waiting
    /// for and waits for again. They replay the match from where they lost it
    /// and may come to holds the others left long ago. A connection that is
    /// back can be lost again at once, so each of them is told until the word
    /// has `arrived`.
    pub fn returned(
        &mut self,
        playing: &[usize],
        awaited: &[usize],
        arrived: impl Fn(GlobalBatch) -> bool,
        wall_ms: u64,
    ) -> Vec<usize> {
        let mut untold = Vec::new();
        for &source in playing {
            if !awaited.contains(&source) {
                self.absent.insert(source, None);
                continue;
            }
            let Some(&told) = self.absent.get(&source) else {
                continue;
            };
            if self.go_on().is_none() || told.is_some_and(|(batch, _)| arrived(batch)) {
                self.absent.remove(&source);
            } else if told.is_none_or(|(_, at_ms)| wall_ms.saturating_sub(at_ms) >= REPEAT_MS) {
                untold.push(source);
            }
        }
        untold
    }

    pub fn confirm_told(&mut self, source: usize, batch: GlobalBatch, wall_ms: u64) {
        self.absent.insert(source, Some((batch, wall_ms)));
    }

    pub fn pending(&self) -> bool {
        self.barrier.is_some() || !self.clips.is_empty()
    }

    pub fn push_clip(&mut self, clip: Clip) {
        self.clips.push_back(clip);
    }

    pub fn pop_clip(&mut self) -> Option<Clip> {
        self.clips.pop_front()
    }

    pub fn has_clips(&self) -> bool {
        !self.clips.is_empty()
    }

    pub fn radar_playing(&self) -> bool {
        self.radar_playing
    }

    pub fn set_radar_playing(&mut self, playing: bool) {
        self.radar_playing = playing;
    }

    pub fn barrier(&self) -> Option<&Barrier> {
        self.barrier.as_ref()
    }

    pub fn start_barrier(&mut self, tick: u64, timed: bool) -> bool {
        let movie_pause = !self.clips.is_empty();
        self.barrier = Some(Barrier {
            point: Point {
                boundary: self.completed.boundary.saturating_add(1),
                tick,
            },
            movie_pause,
            timed,
            ready_ms: None,
            ready_sent_ms: None,
            released: None,
        });
        movie_pause
    }

    pub fn take_barrier_for_release(&mut self) -> Option<Barrier> {
        let barrier = self.barrier.take()?;
        let passed = barrier.point.boundary;
        self.completed = barrier.point;
        self.ready.retain(|_, point| point.boundary > passed);
        self.release = self.release.filter(|point| point.boundary > passed);
        self.clips.clear();
        self.last_chrono_step = None;
        Some(barrier)
    }

    pub fn should_step_chrono(&mut self, bucket: u32) -> bool {
        self.last_chrono_step.replace(bucket) != Some(bucket)
    }

    pub fn queue_opening_clips(
        &mut self,
        basic: &BasicSection,
        rules: Option<&NativeRulesProcessOwner>,
    ) {
        if std::mem::replace(&mut self.opening_queued, true) {
            return;
        }
        // StartScenario683AB0 falls back to Brief if Intro is unresolved.
        // Basic.Action follows the scenario read (683D9C).
        if let Some(rules) = rules {
            let index = |name: Option<&str>| name.map_or(-1, |name| rules.movies().find_index(name));
            let intro = index(basic.intro.as_deref());
            let first = if intro < 0 {
                index(basic.briefing.as_deref())
            } else {
                intro
            };
            for index in [first, index(basic.action.as_deref())] {
                if index >= 0 {
                    self.clips.push_back(Clip::Fullscreen(index));
                }
            }
        }
    }

    /// Takes in another player's word, and returns the answer to it: one
    /// ready at a hold that is over missed being told to go on.
    pub fn receive_signal(&mut self, source: usize, signal: Signal) -> Option<Signal> {
        match signal {
            Signal::NarrativeReady { boundary, .. } if boundary <= self.over().boundary => {
                return self.go_on();
            }
            Signal::NarrativeReady { boundary, tick } => {
                self.record_ready(source, Point { boundary, tick });
            }
            Signal::NarrativeRelease { boundary, tick }
                if boundary > self.completed.boundary
                    && self
                        .release
                        .is_none_or(|release| boundary >= release.boundary) =>
            {
                self.release = Some(Point { boundary, tick });
            }
            _ => {}
        }
        None
    }
}

pub fn enabled(
    session: &super::session::MatchSession,
    has_live_network: bool,
    is_replay_playback: bool,
) -> bool {
    session.network_authored_start().is_some() && has_live_network && !is_replay_playback
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::super::session::CampaignQuorum;
    use super::*;
    use crate::net::global::{GlobalChannel, GlobalConfig};
    use crate::net::reliable::RetryTiming;

    const PLAYING: [usize; 3] = [0, 1, 2];

    /// Takes any number of messages and never sends them.
    fn channel() -> GlobalChannel {
        let config = GlobalConfig {
            send_capacity: usize::MAX,
            ..Default::default()
        };
        GlobalChannel::new(config, RetryTiming::LAN_GUEST_COMPLETED_GLOBAL)
    }

    fn batch() -> GlobalBatch {
        channel().send_reliable_batch(b"", &[]).unwrap()
    }

    /// One player's game: its holds in order, and whether its own part of
    /// the one it stands at is over.
    #[derive(Default)]
    struct Game {
        sync: NarrativeSync,
        passed: usize,
        ready: bool,
        chrono: bool,
        /// Nothing it says or is told gets through.
        cut: bool,
    }

    /// Three games of a match that has a hold at each of `ticks`. Player 0
    /// is the host.
    struct Match {
        games: [Game; 3],
        ticks: Vec<u64>,
        /// Whom the relay said to be absent, and when. Nobody waits for them.
        said: Vec<(u64, u32)>,
        /// How much later each game takes it in.
        late_ms: [u64; 3],
        /// Everything sent so far, and what got through.
        sent: GlobalChannel,
        arrived: Vec<GlobalBatch>,
        now_ms: u64,
    }

    impl Match {
        fn new(ticks: &[u64]) -> Self {
            let mut games: [Game; 3] = Default::default();
            for game in &mut games {
                game.sync.start_barrier(ticks[0], false);
            }
            Self {
                games,
                ticks: ticks.to_vec(),
                said: Vec::new(),
                late_ms: [0; 3],
                sent: channel(),
                arrived: Vec::new(),
                now_ms: 50_000,
            }
        }

        fn relay_says_absent(&mut self, players: u32) {
            self.said.push((self.now_ms, players));
        }

        fn quorum(&self, local: usize) -> CampaignQuorum {
            let known = |said: &&(u64, u32)| said.0 + self.late_ms[local] <= self.now_ms;
            let absent = self.said.iter().rfind(known).map_or(0, |said| said.1);
            CampaignQuorum::new(&PLAYING, absent, 0, local, Some(0))
        }

        /// What does not get through at once is lost.
        fn tell(&mut self, from: usize, to: &[usize], signal: Signal) -> GlobalBatch {
            let endpoints = vec![([127, 0, 0, 1], 1).into(); to.len()];
            let batch = self.sent.send_reliable_batch(b"", &endpoints).unwrap();
            let through = |game: &Self, to: usize| !game.games[from].cut && !game.games[to].cut;
            if to.iter().all(|&to| through(self, to)) {
                self.arrived.push(batch);
            }
            for &to in to {
                if through(self, to)
                    && let Some(answer) = self.games[to].sync.receive_signal(from, signal)
                {
                    assert_eq!(self.games[from].sync.receive_signal(to, answer), None);
                }
            }
            batch
        }

        /// One pass of every game, as `narrative_driver::service` makes it.
        fn pass(&mut self) {
            self.now_ms += 100;
            for local in PLAYING {
                let quorum = self.quorum(local);
                let now_ms = self.now_ms;
                let arrived = |batch| self.arrived.contains(&batch);
                let sync = &mut self.games[local].sync;
                let returned = sync.returned(&PLAYING, &quorum.awaited, arrived, now_ms);
                if let Some(signal) = sync.go_on() {
                    for player in returned {
                        let batch = self.tell(local, &[player], signal);
                        self.games[local].sync.confirm_told(player, batch, now_ms);
                    }
                }
                let game = &mut self.games[local];
                if game.sync.barrier().is_none() {
                    continue;
                }
                let release = game.sync.release_batch();
                let delivered = release.is_some_and(|batch| self.arrived.contains(&batch));
                let step = game.sync.step(&HoldNow {
                    local,
                    awaited: &quorum.awaited,
                    leads: quorum.leads(),
                    ready: game.ready && !game.chrono,
                    chrono: game.chrono,
                    delivered,
                    wall_ms: now_ms,
                });
                let signal = match step {
                    HoldStep::Wait => continue,
                    HoldStep::Pass => {
                        game.sync.take_barrier_for_release().unwrap();
                        game.passed += 1;
                        game.ready = false;
                        if let Some(&tick) = self.ticks.get(game.passed) {
                            game.sync.start_barrier(tick, false);
                        }
                        continue;
                    }
                    HoldStep::TellReady(Point { boundary, tick }) => {
                        Signal::NarrativeReady { boundary, tick }
                    }
                    HoldStep::TellRelease(Point { boundary, tick }) => {
                        Signal::NarrativeRelease { boundary, tick }
                    }
                };
                let batch = self.tell(local, &quorum.peers(), signal);
                self.games[local].sync.confirm_sent(step, batch, now_ms);
            }
        }

        fn run_for(&mut self, ms: u64) {
            for _ in 0..ms.div_ceil(100) {
                self.pass();
            }
        }

        fn passed(&self) -> [usize; 3] {
            [0, 1, 2].map(|game: usize| self.games[game].passed)
        }

        fn ready(&mut self, players: &[usize]) {
            for &player in players {
                self.games[player].ready = true;
            }
        }
    }

    #[test]
    fn a_running_scenario_movie_preserves_only_its_active_narrative_service() {
        let mut sync = NarrativeSync::default();
        sync.push_clip(Clip::Fullscreen(0));
        assert!(
            sync.pending(),
            "routing the stage result must wait for a queued clip"
        );
        assert!(!sync.owns_fullscreen(true));
        assert!(sync.start_barrier(2, false), "a clip pauses the scenario");
        assert!(sync.owns_fullscreen(true));
        assert!(!sync.owns_fullscreen(false));
    }

    #[test]
    fn a_watcher_and_a_receipt_from_the_wrong_tick_cannot_release_the_players() {
        let mut sync = NarrativeSync::default();
        sync.start_barrier(31, false);
        let step = |sync: &mut NarrativeSync, wall_ms| {
            sync.step(&HoldNow {
                local: 0,
                awaited: &[0, 1],
                leads: true,
                ready: true,
                chrono: false,
                delivered: false,
                wall_ms,
            })
        };
        let point = Point {
            boundary: 1,
            tick: 31,
        };
        let ready = |tick| Signal::NarrativeReady { boundary: 1, tick };
        assert_eq!(sync.receive_signal(1, ready(32)), None);
        assert_eq!(sync.receive_signal(2, ready(31)), None);
        assert_eq!(step(&mut sync, 100), HoldStep::TellReady(point));
        assert_eq!(sync.receive_signal(1, ready(31)), None);
        assert_eq!(step(&mut sync, 200), HoldStep::TellRelease(point));
        // It leaves once the other has its word, or after a while without.
        sync.confirm_sent(HoldStep::TellRelease(point), batch(), 200);
        assert_eq!(step(&mut sync, 300), HoldStep::Wait);
        assert_eq!(step(&mut sync, 200 + RELEASE_DELIVERY_MS), HoldStep::Pass);
    }

    /// The others leave a hold together once everyone is ready, however long
    /// one of them takes, as long as that player is there.
    #[test]
    fn a_player_who_is_there_but_slow_is_waited_for() {
        let mut game = Match::new(&[900]);
        game.ready(&[0, 1]);
        game.run_for(170_000);
        assert_eq!(game.passed(), [0, 0, 0]);
        game.ready(&[2]);
        game.run_for(1_000);
        assert_eq!(game.passed(), [1, 1, 1]);
    }

    /// A clip that never ends on one PC, or a player who never gets there,
    /// holds the others for `HOLD_TIMEOUT_MS`. Nobody is thrown out.
    #[test]
    fn a_player_who_never_gets_ready_does_not_hold_the_others_forever() {
        for stuck in PLAYING {
            let mut game = Match::new(&[900]);
            game.ready(&[0, 1, 2]);
            game.games[stuck].ready = false;
            game.run_for(HOLD_TIMEOUT_MS - 1_000);
            assert_eq!(game.passed(), [0, 0, 0], "player {stuck}");
            game.run_for(2_000);
            assert_eq!(game.passed(), [1, 1, 1], "player {stuck}");
        }
    }

    /// The others go on once nobody waits for a missing player any longer,
    /// the host among them. Back again, that player passes the holds the
    /// others left, cutting its clip short, and the next one waits for all.
    #[test]
    fn a_missing_player_is_left_behind_and_passes_the_released_holds_when_back() {
        for missing in PLAYING {
            let mut game = Match::new(&[900, 1_500, 2_700]);
            let others: Vec<usize> = PLAYING.into_iter().filter(|&p| p != missing).collect();
            let left = |holds: usize| PLAYING.map(|p| if p == missing { 0 } else { holds });
            game.games[missing].cut = true;
            game.ready(&others);
            game.run_for(30_000);
            assert_eq!(game.passed(), [0; 3], "still waited for");
            game.relay_says_absent(1 << missing);
            game.run_for(1_000);
            assert_eq!(game.passed(), left(1), "player {missing} is missing");
            game.ready(&others);
            game.run_for(1_000);
            assert_eq!(game.passed(), left(2), "player {missing} is missing");
            game.ready(&others);

            game.games[missing].cut = false;
            game.relay_says_absent(0);
            game.pass();
            let back = &game.games[missing];
            assert!(back.passed > 0 || back.sync.at_released_hold());
            game.run_for(500);
            assert_eq!(game.passed(), [2; 3], "player {missing} is back");
            assert!(!game.games[missing].sync.at_released_hold());
            game.run_for(20_000);
            assert_eq!(game.passed(), [2; 3], "it is waited for again");
            game.ready(&[missing]);
            game.run_for(1_000);
            assert_eq!(game.passed(), [3; 3]);
        }
    }

    /// A connection that is back can be lost again before the others' word
    /// gets through. They repeat it until it has, and then no more.
    #[test]
    fn a_player_whose_connection_comes_and_goes_is_told_in_the_end() {
        let mut game = Match::new(&[900, 1_500]);
        game.games[2].cut = true;
        game.ready(&[0, 1]);
        game.run_for(1_000);
        game.relay_says_absent(0b100);
        game.run_for(1_000);
        // The relay heard it for a moment, and then too short a silence again.
        game.relay_says_absent(0);
        game.run_for(20_000);
        assert_eq!(game.passed(), [1, 1, 0]);
        game.games[2].cut = false;
        game.run_for(REPEAT_MS);
        assert_eq!(game.passed(), [1; 3], "though its own clip still plays");
        let sent = game.sent.queued_send_count();
        game.run_for(10_000);
        assert_eq!(game.sent.queued_send_count(), sent);
    }

    /// The host can hear of the return when it has told the other to go on
    /// without that player, and has not left the hold itself.
    #[test]
    fn a_player_who_is_back_while_the_word_goes_out_is_told_too() {
        let mut game = Match::new(&[900]);
        game.late_ms = [200, 0, 0];
        game.games[2].cut = true;
        game.ready(&[0, 1]);
        game.run_for(1_000);
        game.relay_says_absent(0b100);
        game.pass();
        game.games[2].cut = false;
        game.relay_says_absent(0);
        game.run_for(1_000);
        assert_eq!(game.passed(), [1; 3], "though its own clip still plays");
    }

    /// A player who missed only the word to go on asks again, and is told.
    #[test]
    fn a_player_cut_off_as_the_others_go_on_is_told_when_it_asks_again() {
        let mut game = Match::new(&[900]);
        game.ready(&[0, 1, 2]);
        // Its Ready got through, and then nothing.
        for (player, tick) in [(2, 900), (1, 900)] {
            game.tell(player, &[0], Signal::NarrativeReady { boundary: 1, tick });
        }
        game.games[2].cut = true;
        game.run_for(RELEASE_DELIVERY_MS + 1_000);
        assert_eq!(game.passed(), [1, 1, 0]);
        game.games[2].cut = false;
        game.run_for(REPEAT_MS + 1_000);
        assert_eq!(game.passed(), [1, 1, 1]);
    }

    /// The host drops out after everyone was ready, before it said so.
    #[test]
    fn whoever_stands_in_for_the_host_knows_who_is_ready() {
        let mut game = Match::new(&[900]);
        game.ready(&[1, 2]);
        game.run_for(10_000);
        game.games[0].cut = true;
        game.run_for(30_000);
        game.relay_says_absent(0b001);
        game.run_for(REPEAT_MS + 1_000);
        assert_eq!(game.passed(), [0, 1, 1]);
    }

    /// The host comes back while another player leads the hold the others
    /// stand at, or just after they left it. The games need not notice it at
    /// the same moment, so for a while two of them can lead. Once all of them
    /// know, nobody leaves a hold without the host, and nobody is left behind.
    #[test]
    fn a_host_who_comes_back_while_another_player_leads_holds_nobody() {
        const LAST_READY: u64 = 80;
        for late_ms in [[0; 3], [0, 800, 5_000], [5_000, 800, 0], [800, 5_000, 0]] {
            for back_after in (0..160).step_by(3) {
                let mut game = Match::new(&[900, 1_500]);
                game.late_ms = late_ms;
                game.games[0].cut = true;
                game.ready(&[1, 2]);
                game.run_for(1_000);
                game.relay_says_absent(0b001);
                game.run_for(10_000);
                assert_eq!(game.passed(), [0, 1, 1]);
                game.ready(&[1]);
                for pass in 0..200 {
                    if pass == back_after {
                        game.games[0].cut = false;
                        game.relay_says_absent(0);
                    }
                    if pass == LAST_READY {
                        game.ready(&[2]);
                    }
                    game.pass();
                }
                let case = format!("back after {back_after}, taken in {late_ms:?} ms later");
                if back_after * 100 + 5_000 < LAST_READY * 100 {
                    assert_eq!(game.passed(), [1; 3], "{case}: the host is waited for");
                }
                game.ready(&[0]);
                game.run_for(5_000);
                assert_eq!(game.passed(), [2; 3], "{case}");
            }
        }
    }

    /// A chrono effect changes the world, so it runs to its end on every PC.
    #[test]
    fn a_chrono_effect_is_never_cut_short() {
        let mut game = Match::new(&[900]);
        game.ready(&[0, 1]);
        game.games[2].chrono = true;
        game.relay_says_absent(0b100);
        game.run_for(1_000);
        assert_eq!(game.passed(), [1, 1, 0]);
        game.relay_says_absent(0);
        game.run_for(1_000);
        assert!(game.games[2].sync.at_released_hold());
        assert_eq!(game.passed(), [1, 1, 0]);
        game.games[2].chrono = false;
        game.run_for(1_000);
        assert_eq!(game.passed(), [1, 1, 1]);
    }

    /// Two players online have always waited for each other. They still do,
    /// but the one left alone plays on instead of losing the mission.
    #[test]
    fn a_player_left_alone_plays_on() {
        let quorum = CampaignQuorum::new(&[0, 1], 0b01, 0b01, 1, Some(0));
        assert!(quorum.leads());
        assert_eq!(quorum.awaited, [1]);
        assert!(quorum.peers().is_empty());
        let mut sync = NarrativeSync::default();
        sync.start_barrier(5, false);
        let now = |delivered, wall_ms| HoldNow {
            local: 1,
            awaited: &[1],
            leads: true,
            ready: true,
            chrono: false,
            delivered,
            wall_ms,
        };
        let step = sync.step(&now(false, 10));
        assert!(matches!(step, HoldStep::TellRelease(_)));
        sync.confirm_sent(step, batch(), 10);
        assert_eq!(sync.step(&now(true, 20)), HoldStep::Pass);
    }
}
