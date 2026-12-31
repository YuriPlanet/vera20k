//! VERA teammate cursors (`[VERA] TeammateCursors=`,
//! `docs/en/teammate-cursors.md`): where the players sharing the local
//! player's start, and so its House, point on the battlefield, and which
//! objects they have selected.
//!
//! Like beacons and chat this is client-local and out of band. A player's
//! game sends its battlefield pointer and its selection to the connected players who share its
//! House, as a small global message that is never acknowledged or sent again:
//! a lost one is replaced by the next.
//! Nothing here reaches the command queue, the lockstep frame, a replay or a
//! saved game, and nothing in the simulation reads it.

use std::collections::BTreeMap;

use crate::app::match_runtime::network_match;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::net::lan_messages::ingame::{TeammateCursorMessage, TeammateSelectionMessage};
use crate::sim::intern::InternedId;

/// The shortest time between two sends: ten a second.
const SEND_INTERVAL_MS: u64 = 100;
/// A pointer at rest is sent again this often, so a lost message heals.
const KEEPALIVE_MS: u64 = 1_000;
/// A cursor not heard of for this long is no longer drawn.
const EXPIRE_MS: u64 = 2_500;
/// The drawn cursor reaches a received point in this time, a little over the
/// send interval, so it moves without stopping between messages.
const GLIDE_MS: u64 = 120;
/// A sender's older message is dropped only this soon after its newest one:
/// a renewed connection may count from zero again.
const REORDER_MS: u64 = 1_000;

/// The time from `at_ms` to `now_ms`. The Windows clock starts over after 49
/// days of uptime; a time still to come then counts as long gone.
fn since(at_ms: u64, now_ms: u64) -> u64 {
    now_ms.checked_sub(at_ms).unwrap_or(u64::MAX)
}

/// One player's cursor, in world pixels.
#[derive(Debug, Clone, Copy)]
struct PeerCursor {
    sequence: u32,
    heard_ms: u64,
    /// `None` once the player points at no battlefield.
    glide: Option<Glide>,
}

#[derive(Debug, Clone, Copy)]
struct Glide {
    from: [f32; 2],
    to: [f32; 2],
}

impl PeerCursor {
    fn position(&self, now_ms: u64) -> Option<[f32; 2]> {
        let glide = self.glide?;
        let age = since(self.heard_ms, now_ms);
        if age >= EXPIRE_MS {
            return None;
        }
        let part = age.min(GLIDE_MS) as f32 / GLIDE_MS as f32;
        Some(std::array::from_fn(|axis| {
            glide.from[axis] + (glide.to[axis] - glide.from[axis]) * part
        }))
    }
}

/// What the local player last sent.
#[derive(Debug, Clone, Copy, Default)]
struct Sent {
    point: Option<[i32; 2]>,
    at_ms: Option<u64>,
}

/// One player's selection: the last one received whole, and the parts of the
/// one arriving.
#[derive(Debug, Default)]
struct PeerSelection {
    ids: Vec<u64>,
    whole_ms: Option<u64>,
    number: u16,
    heard_ms: Option<u64>,
    parts: Vec<Option<Vec<u64>>>,
}

/// The selection the local player last sent.
#[derive(Debug, Default)]
struct SentSelection {
    ids: Vec<u64>,
    number: u16,
    at_ms: Option<u64>,
}

/// The received cursors and selections by participant, and the local
/// player's send clocks.
#[derive(Debug, Default)]
pub struct TeammateCursors {
    peers: BTreeMap<usize, PeerCursor>,
    looked_ms: Option<u64>,
    sent: Sent,
    selections: BTreeMap<usize, PeerSelection>,
    sent_selection: SentSelection,
}

impl TeammateCursors {
    /// The message owed now for the local pointer `point`, in world pixels;
    /// `None` when it points at no battlefield.
    pub fn due(&mut self, point: Option<[i32; 2]>, now_ms: u64) -> Option<TeammateCursorMessage> {
        let rested = self.sent.at_ms.map(|at| since(at, now_ms));
        let wait = if point != self.sent.point {
            SEND_INTERVAL_MS
        } else if point.is_some() {
            KEEPALIVE_MS
        } else {
            // A lost "gone" message heals by itself: the cursor expires.
            return None;
        };
        if rested.is_some_and(|rested| rested < wait) {
            return None;
        }
        self.sent = Sent {
            point,
            at_ms: Some(now_ms),
        };
        Some(TeammateCursorMessage { point })
    }

    /// Takes participant `source`'s message. Datagrams can overtake each
    /// other, so one older than the newest is dropped.
    pub fn receive(
        &mut self,
        source: usize,
        sequence: u32,
        message: TeammateCursorMessage,
        now_ms: u64,
    ) {
        let last = self.peers.get(&source);
        if last.is_some_and(|last| {
            since(last.heard_ms, now_ms) < REORDER_MS
                && sequence.wrapping_sub(last.sequence) as i32 <= 0
        }) {
            return;
        }
        let glide = message.point.map(|point| {
            let to = point.map(|value| value as f32);
            // A cursor that was not shown appears where it is.
            let from = last.and_then(|last| last.position(now_ms)).unwrap_or(to);
            Glide { from, to }
        });
        self.peers.insert(
            source,
            PeerCursor {
                sequence,
                heard_ms: now_ms,
                glide,
            },
        );
    }

    /// Every cursor heard of lately: its participant and world-pixel point.
    pub fn positions(&self, now_ms: u64) -> impl Iterator<Item = (usize, [f32; 2])> + '_ {
        self.peers
            .iter()
            .filter_map(move |(&source, peer)| Some((source, peer.position(now_ms)?)))
    }

    /// Whether to look at the local pointer and selection again, at most ten
    /// times a second.
    pub fn look_due(&mut self, now_ms: u64) -> bool {
        let due = self
            .looked_ms
            .is_none_or(|at| since(at, now_ms) >= SEND_INTERVAL_MS);
        if due {
            self.looked_ms = Some(now_ms);
        }
        due
    }

    /// The messages owed now for the local selection `ids`.
    pub fn selection_due(&mut self, ids: Vec<u64>, now_ms: u64) -> Vec<TeammateSelectionMessage> {
        let sent = &mut self.sent_selection;
        let rested = sent
            .at_ms
            .is_none_or(|at| since(at, now_ms) >= KEEPALIVE_MS);
        // An emptied selection whose message was lost expires by itself.
        if ids == sent.ids && (ids.is_empty() || !rested) {
            return Vec::new();
        }
        sent.ids = ids;
        sent.at_ms = Some(now_ms);
        sent.number = sent.number.wrapping_add(1);
        TeammateSelectionMessage::split(sent.number, &sent.ids)
    }

    /// Takes one part of participant `source`'s selection. A selection
    /// replaces the shown one once every part is here, so a lost part leaves
    /// the older one until the next send.
    pub fn receive_selection(
        &mut self,
        source: usize,
        message: TeammateSelectionMessage,
        now_ms: u64,
    ) {
        let peer = self.selections.entry(source).or_default();
        let recent = peer
            .heard_ms
            .is_some_and(|at| since(at, now_ms) < REORDER_MS);
        let ahead = message.number.wrapping_sub(peer.number) as i16;
        if recent && ahead < 0 {
            return;
        }
        let count = usize::from(message.parts);
        if !recent || ahead != 0 || peer.parts.len() != count {
            peer.number = message.number;
            peer.parts = vec![None; count];
        }
        peer.heard_ms = Some(now_ms);
        if let Some(part) = peer.parts.get_mut(usize::from(message.part)) {
            *part = Some(message.ids);
        }
        if peer.parts.iter().all(Option::is_some) {
            peer.ids = peer.parts.iter().flatten().flatten().copied().collect();
            peer.whole_ms = Some(now_ms);
        }
    }

    /// Every selection heard of lately: its participant and stable ids.
    pub fn selections(&self, now_ms: u64) -> impl Iterator<Item = (usize, &[u64])> + '_ {
        self.selections.iter().filter_map(move |(&source, peer)| {
            (since(peer.whole_ms?, now_ms) < EXPIRE_MS)
                .then_some((source, peer.ids.as_slice()))
        })
    }

    /// Changes whenever the cursors and selections drawn at `now_ms` do, to the pixel.
    pub fn picture_key(&self, now_ms: u64) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (source, [x, y]) in self.positions(now_ms) {
            (source, x.round() as i32, y.round() as i32).hash(&mut hasher);
        }
        for (source, ids) in self.selections(now_ms) {
            (source, ids).hash(&mut hasher);
        }
        hasher.finish()
    }
}

/// The local House while participant `source` controls it too and it is not
/// defeated: only players sharing a start trade cursors, allies do not.
pub fn shared_house(
    session: &MatchSession,
    sim_runtime: &SimHost,
    source: usize,
) -> Option<InternedId> {
    // The launch roster still names a player after their connection leaves.
    // Drop their marks immediately, even if a final packet arrives late.
    if network_match::local_source(session)? == source
        || !session.network_connected_source_indices().contains(&source)
    {
        return None;
    }
    let sim = &sim_runtime.runtime()?.simulation;
    let local = sim.session().current_house()?;
    let owner = sim.interner().get(&session.network_source_owner(source)?)?;
    let plays = sim
        .houses()
        .get(&local)
        .is_some_and(|house| !house.is_defeated());
    (owner == local && plays).then_some(local)
}

/// The connected participants the local player's cursor goes to.
pub fn recipients(session: &MatchSession, sim_runtime: &SimHost) -> Vec<usize> {
    network_match::nodes(session)
        .into_iter()
        .skip(1)
        .filter(|&source| shared_house(session, sim_runtime, source).is_some())
        .collect()
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> TeammateCursorMessage {
        TeammateCursorMessage {
            point: Some([x, y]),
        }
    }

    const GONE: TeammateCursorMessage = TeammateCursorMessage { point: None };

    fn shown(cursors: &TeammateCursors, now: u64) -> Vec<(usize, [f32; 2])> {
        cursors.positions(now).collect()
    }

    #[test]
    fn a_moving_pointer_is_sent_ten_times_a_second_and_a_still_one_once() {
        let mut cursors = TeammateCursors::default();
        assert_eq!(cursors.due(None, 0), None, "nothing to take back yet");
        assert_eq!(cursors.due(Some([1, 1]), 0), Some(at(1, 1)));
        assert_eq!(cursors.due(Some([2, 2]), 99), None);
        assert_eq!(cursors.due(Some([3, 3]), 100), Some(at(3, 3)));
        assert_eq!(cursors.due(Some([3, 3]), 1_099), None);
        assert_eq!(cursors.due(Some([3, 3]), 1_100), Some(at(3, 3)));
        assert_eq!(cursors.due(None, 1_200), Some(GONE));
        assert_eq!(cursors.due(None, 60_000), None);
    }

    #[test]
    fn sending_and_expiry_survive_a_clock_that_starts_over() {
        let mut cursors = TeammateCursors::default();
        let late = u64::from(u32::MAX);
        assert!(cursors.look_due(late) && cursors.look_due(5));
        assert!(cursors.due(Some([1, 1]), late).is_some());
        assert!(cursors.due(Some([1, 1]), 5).is_some());
        assert!(!cursors.selection_due(vec![7], late).is_empty());
        assert!(!cursors.selection_due(vec![7], 5).is_empty());
        cursors.receive(1, 1, at(10, 10), late);
        assert_eq!(shown(&cursors, 5), []);
        cursors.receive(1, 2, at(20, 20), 6);
        assert_eq!(shown(&cursors, 6), [(1, [20.0, 20.0])]);
    }

    #[test]
    fn a_received_cursor_appears_in_place_then_glides() {
        let mut cursors = TeammateCursors::default();
        cursors.receive(2, 5, at(100, 40), 1_000);
        assert_eq!(shown(&cursors, 1_000), [(2, [100.0, 40.0])]);
        cursors.receive(2, 6, at(200, 40), 1_200);
        assert_eq!(shown(&cursors, 1_200), [(2, [100.0, 40.0])]);
        assert_eq!(shown(&cursors, 1_260), [(2, [150.0, 40.0])]);
        assert_eq!(shown(&cursors, 1_400), [(2, [200.0, 40.0])]);
        assert_ne!(cursors.picture_key(1_200), cursors.picture_key(1_260));
        assert_eq!(cursors.picture_key(1_400), cursors.picture_key(1_500));
    }

    #[test]
    fn a_cursor_leaves_on_its_message_or_when_it_falls_silent() {
        let mut cursors = TeammateCursors::default();
        cursors.receive(1, 1, at(10, 10), 0);
        cursors.receive(3, 1, at(20, 20), 0);
        cursors.receive(1, 2, GONE, 100);
        assert_eq!(shown(&cursors, 100), [(3, [20.0, 20.0])]);
        assert_eq!(shown(&cursors, 2_500), []);
    }

    #[test]
    fn an_overtaken_message_is_dropped_but_a_restarted_count_is_not() {
        let mut cursors = TeammateCursors::default();
        cursors.receive(1, u32::MAX, at(10, 10), 0);
        cursors.receive(1, 0, at(20, 20), 100);
        cursors.receive(1, u32::MAX, at(10, 10), 110);
        assert_eq!(shown(&cursors, 400), [(1, [20.0, 20.0])]);
        cursors.receive(1, 900, at(30, 30), 500);
        cursors.receive(1, 3, at(40, 40), 1_500);
        assert_eq!(shown(&cursors, 1_700), [(1, [40.0, 40.0])]);
    }

    #[test]
    fn a_selection_is_sent_when_it_changes_and_repeated_while_it_lasts() {
        let mut cursors = TeammateCursors::default();
        assert!(cursors.look_due(0));
        assert!(!cursors.look_due(99));
        assert!(cursors.look_due(100));
        assert!(cursors.selection_due(vec![], 0).is_empty());
        assert_eq!(cursors.selection_due(vec![7], 100)[0].ids, [7]);
        assert!(cursors.selection_due(vec![7], 1_099).is_empty());
        assert_eq!(cursors.selection_due(vec![7], 1_100)[0].ids, [7]);
        assert!(cursors.selection_due(vec![], 1_200)[0].ids.is_empty());
        assert!(cursors.selection_due(vec![], 9_000).is_empty());
    }

    #[test]
    fn a_selection_shows_once_whole_and_leaves_when_emptied_or_silent() {
        let shown = |cursors: &TeammateCursors, now| {
            cursors
                .selections(now)
                .map(|(_, ids)| ids.len())
                .sum::<usize>()
        };
        let ids: Vec<u64> = (0..60).collect();
        let [first, second] = <[_; 2]>::try_from(TeammateSelectionMessage::split(2, &ids)).unwrap();
        let one = TeammateSelectionMessage::split(1, &[5]).remove(0);
        let mut cursors = TeammateCursors::default();
        cursors.receive_selection(1, one.clone(), 0);
        cursors.receive_selection(1, second, 100);
        assert_eq!(shown(&cursors, 100), 1, "half of the next one is here");
        cursors.receive_selection(1, first, 110);
        assert_eq!(shown(&cursors, 110), 60);
        cursors.receive_selection(1, one, 120);
        assert_eq!(shown(&cursors, 120), 60, "an overtaken older one");
        assert_eq!(shown(&cursors, 2_610), 0, "silent");
        let none = TeammateSelectionMessage::split(3, &[]).remove(0);
        cursors.receive_selection(1, none, 200);
        assert_eq!(shown(&cursors, 200), 0);
    }

    /// A LAN match of the local player and two others, each with its House
    /// (one for the first two on a `shared_start`), and
    /// the pairs in `allied` holding one-way alliances.
    fn match_of_three(
        shared_start: bool,
        allied: &[(usize, usize)],
        defeated: Option<usize>,
    ) -> (MatchSession, SimHost) {
        use crate::app::match_runtime::session::NetworkReturnContext;
        let mut launch = crate::skirmish_launch::battle_session("CURSOR.MAP", &[]);
        for (index, name) in [(1, "Friend"), (2, "Rival")] {
            let mut guest = launch.local_player().clone();
            guest.raw_slot_index = Some(index);
            guest.slot.color_index = index;
            guest.name = name.into();
            launch.humans.push(guest);
        }
        if shared_start {
            use crate::skirmish_launch::LaunchStartPosition::Position;
            launch.humans[0].slot.start_position = Position(1);
            launch.humans[1].slot.start_position = Position(1);
        }
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, Some(7), false)
            .unwrap();
        session.set_network_start_seed(123).unwrap();
        session.prepare_network_timing(2, || 0).unwrap();
        session.freeze_network_start(123, None).unwrap();
        let mut sim = crate::sim::world::Simulation::with_seed(1);
        let owners = [0, 1, 2].map(|source| session.network_source_owner(source).unwrap());
        for (index, owner) in owners.iter().enumerate() {
            let owner = sim.intern(owner);
            if sim.houses().get(&owner).is_some() {
                continue;
            }
            let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10);
            house.set_is_defeated_for_test(defeated == Some(index));
            sim.houses_mut_for_test().register(house);
            if index == 0 {
                sim.session_mut_for_test()
                    .set_current_house_for_test(Some(owner));
            }
        }
        for &(asker, other) in allied {
            sim.house_alliances_mut_for_test()
                .entry(owners[asker].to_ascii_uppercase())
                .or_default()
                .insert(owners[other].to_ascii_uppercase());
        }
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(crate::sim::runtime::SimRuntime::from_simulation(sim)));
        (session, host)
    }

    #[test]
    fn only_players_sharing_a_start_and_still_playing_trade_cursors() {
        const NOBODY: [usize; 0] = [];
        let to = |shared_start, allied: &[(usize, usize)], defeated| {
            let (session, host) = match_of_three(shared_start, allied, defeated);
            recipients(&session, &host)
        };
        assert_eq!(to(true, &[], None), [1]);
        assert_eq!(to(true, &[], Some(0)), NOBODY, "a defeated House");
        assert_eq!(to(false, &[], None), NOBODY);
        assert_eq!(to(false, &[(0, 1), (1, 0)], None), NOBODY, "an ally");
        assert_eq!(to(true, &[(0, 2), (2, 0)], None), [1], "an ally beside");
    }

    #[test]
    fn a_departed_players_marks_disappear_before_their_packets_expire() {
        let (mut session, host) = match_of_three(true, &[], None);
        assert!(shared_house(&session, &host, 1).is_some());
        assert!(session.disconnect_network_participant(1));
        assert!(session.network_source_owner(1).is_some());
        assert_eq!(shared_house(&session, &host, 1), None);
        assert!(recipients(&session, &host).is_empty());
    }
}
