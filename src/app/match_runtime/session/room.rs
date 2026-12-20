//! The network room's seats and people: capacity and row limits, observers
//! and spectators, the spectator queue, VERA team rooms, seat picks, people
//! limits, and the free, open and join rows the WOL slot tests scan.

use crate::skirmish_launch::{LaunchTeam, NETWORK_PLAYER_SLOT_COUNT, SkirmishLocalSlot};

use super::{
    MatchSession, NetworkPhase, NetworkRoom, NetworkRowKind, NetworkSession, NetworkVacancy,
    SeatPick, host_extra_row, mode_default_team, row_limit,
};

impl MatchSession {
    pub fn network_setup_capacity(&self) -> Option<i32> {
        match &self.network.as_ref()?.phase {
            NetworkPhase::Setup { capacity, .. } => Some(
                self.campaign_room()
                    .map_or(*capacity, |room| i32::from(room.player_limit())),
            ),
            _ => None,
        }
    }

    /// 5EB060/5E6440 service row limit (LAN 8, WOL 6 or a tournament
    /// room's 2) of the active visit.
    pub fn network_row_limit(&self) -> Option<i32> {
        let network = self.network.as_ref()?;
        Some(
            if self
                .network_setup_capacity()
                .is_some_and(|capacity| capacity > 8)
            {
                NETWORK_PLAYER_SLOT_COUNT as i32
            } else {
                row_limit(network.return_context.session_mode(), network.room)
            },
        )
    }

    /// The WOL game channel's kind; set when its setup opens, before the
    /// first map selection.
    pub fn set_network_room(&mut self, room: NetworkRoom) {
        if let Some(network) = self.network.as_mut() {
            network.room = room;
        }
    }

    pub fn network_room(&self) -> NetworkRoom {
        self.network
            .as_ref()
            .map(|network| network.room)
            .unwrap_or_default()
    }

    pub fn network_observer_row(&self) -> Option<u8> {
        match &self.network.as_ref()?.phase {
            NetworkPhase::Setup { observer_row, .. } => *observer_row,
            _ => None,
        }
    }

    /// Whether this is one of VERA's own rooms, where observers may take
    /// any number of rows (the Setup phase's `several_observers`).
    pub fn network_several_observers(&self) -> bool {
        self.network.as_ref().is_some_and(|network| {
            matches!(
                network.phase,
                NetworkPhase::Setup {
                    several_observers: true,
                    ..
                }
            )
        })
    }

    /// The row is open for an observer or holds one.
    pub fn network_row_for_observer(&self, row: u8) -> bool {
        self.network_vacancy(row) == Some(NetworkVacancy::OpenObserver)
            || self.network_setup().is_some_and(|launch| {
                launch
                    .humans
                    .iter()
                    .any(|human| human.raw_slot_index == Some(row) && human.is_observer())
            })
    }

    /// Whether the host of a VERA room keeps a spectator row open.
    pub fn set_network_spectators(&mut self, open: bool) -> anyhow::Result<()> {
        anyhow::ensure!(self.host, "only the host opens spectator rows");
        if let Some(NetworkSession {
            phase: NetworkPhase::Setup {
                open_spectators, ..
            },
            ..
        }) = self.network.as_mut()
        {
            *open_spectators = open;
        }
        self.keep_spectator_row()
    }

    /// The most people the host of a VERA room lets in (its Create Game
    /// choice), players and spectators together.
    pub fn set_network_people_limit(&mut self, people: u8) -> anyhow::Result<()> {
        anyhow::ensure!(self.host, "only the host limits the room");
        let Some(NetworkSession {
            phase:
                NetworkPhase::Setup {
                    people_limit,
                    several_observers: true,
                    ..
                },
            ..
        }) = self.network.as_mut()
        else {
            anyhow::bail!("only VERA's rooms limit their people");
        };
        *people_limit = people.clamp(2, NETWORK_PLAYER_SLOT_COUNT as u8);
        Ok(())
    }

    /// VERA's join queue (`launch.options.queue`): the spectators waiting
    /// for a seat, by name, first first.
    pub fn network_queue(&self) -> &[String] {
        self.network_setup()
            .map(|launch| launch.options.queue.as_slice())
            .unwrap_or_default()
    }

    /// Where participant `index` waits in the join queue, 1 for the first.
    pub fn network_queue_place(&self, index: usize) -> Option<usize> {
        let launch = self.network_setup()?;
        let name = &launch.humans.get(index)?.name;
        let place = launch
            .options
            .queue
            .iter()
            .position(|queued| queued == name)?;
        Some(place + 1)
    }

    /// Whether this VERA room queues the spectators who ask to play while
    /// no seat is free.
    pub fn network_queue_open(&self) -> bool {
        matches!(
            self.network.as_ref().map(|network| &network.phase),
            Some(NetworkPhase::Setup {
                join_queue: true,
                ..
            })
        )
    }

    /// The first queued spectator eligible for the host's Seat action.
    pub fn network_queue_next(&self) -> Option<usize> {
        let launch = self.network_setup()?;
        if !self.host || launch.options.queue.is_empty() {
            return None;
        }
        let eligible = self.network_playable_spectator_rows();
        launch.options.queue.iter().find_map(|name| {
            launch.humans.iter().position(|human| {
                human.name == *name
                    && human.is_observer()
                    && human
                        .raw_slot_index
                        .is_some_and(|row| eligible.contains(&row))
            })
        })
    }

    /// The online lobby refused the join queue: the room goes on without
    /// one, and its spectators keep watching. Returns whether anyone
    /// waited.
    pub fn stop_network_queue(&mut self) -> anyhow::Result<bool> {
        anyhow::ensure!(self.host, "only the host keeps the join queue");
        if let Some(NetworkSession {
            phase: NetworkPhase::Setup { join_queue, .. },
            ..
        }) = self.network.as_mut()
        {
            *join_queue = false;
        }
        let queue = &mut self.editable_network_setup()?.options.queue;
        let waited = !queue.is_empty();
        queue.clear();
        Ok(waited)
    }

    /// A spectator asking to play while no seat is free joins the end of
    /// the join queue, once.
    pub(super) fn queue_network_spectator(&mut self, index: usize) -> anyhow::Result<()> {
        if !self.network_queue_open() {
            return Ok(());
        }
        let launch = self.editable_network_setup()?;
        let name = &launch.humans[index].name;
        if !launch.options.queue.contains(name) {
            launch.options.queue.push(name.clone());
        }
        Ok(())
    }

    /// Participant `index` leaves the join queue. Returns whether it waited
    /// there.
    pub(super) fn leave_network_queue(&mut self, index: usize) -> anyhow::Result<bool> {
        let launch = self.editable_network_setup()?;
        let name = &launch.humans[index].name;
        let waited = launch.options.queue.len();
        launch.options.queue.retain(|queued| queued != name);
        Ok(launch.options.queue.len() != waited)
    }

    /// Whether this is a VERA room whose mode policy seats players on teams
    /// (`room_teams`), with allying allowed outside a clan room. Its rows list
    /// under team headers.
    pub fn network_team_room(&self) -> bool {
        let Some(NetworkPhase::Setup {
            launch,
            several_observers: true,
            ..
        }) = self.network.as_ref().map(|network| &network.phase)
        else {
            return false;
        };
        launch.mode.allies_allowed
            && launch.mode.class.policy().room_teams
            && !self.network_room().clan
    }

    /// The Teams count of a VERA room that seats players on teams
    /// ([`Self::network_team_room`]), or `None` while Teams is Off.
    pub fn network_teams(&self) -> Option<u8> {
        self.network_team_room()
            .then(|| self.network_setup()?.options.teams)
            .flatten()
    }

    /// The host sets a VERA room's Teams: Off, or a count in
    /// [`crate::skirmish_launch::ROOM_TEAMS`]. With a count every seated
    /// player then has one of its teams. Off makes the room one box,
    /// free-for-all: every player and AI gets the mode's default team and
    /// keeps it (`admit_network_team`). People keep a start they share, as
    /// players who pick one start share its House, but an AI on a start
    /// someone else holds goes back to Random. Its bases are no longer
    /// shared, so players and AI that no longer fit give up their seats.
    pub fn set_network_teams(&mut self, teams: Option<u8>) -> anyhow::Result<()> {
        anyhow::ensure!(self.host, "only the host sets the room's teams");
        let launch = self.editable_network_setup()?;
        let teams = teams.filter(|teams| crate::skirmish_launch::ROOM_TEAMS.contains(teams));
        let was = launch.options.teams;
        launch.options.teams = teams;
        if teams.is_none() && was.is_some() {
            let default = mode_default_team(&launch.mode);
            let humans = launch.humans.iter_mut().map(|human| &mut human.slot.team);
            for team in humans.chain(launch.opponents.iter_mut().map(|ai| &mut ai.team)) {
                *team = default;
            }
            // An AI shares a start only where Team Starts gave it its team's
            // base; people keep one they share (VERA shared control).
            let held: Vec<_> = launch
                .humans
                .iter()
                .filter(|human| human.raw_slot_index.is_some() && !human.is_observer())
                .map(|human| human.slot.start_position)
                .chain(launch.opponents.iter().map(|ai| ai.start_position))
                .collect();
            for ai in &mut launch.opponents {
                let shared = held
                    .iter()
                    .filter(|held| **held == ai.start_position)
                    .count()
                    > 1;
                if shared
                    && matches!(
                        ai.start_position,
                        crate::skirmish_launch::LaunchStartPosition::Position(_)
                    )
                {
                    ai.start_position = crate::skirmish_launch::LaunchStartPosition::Auto;
                }
            }
        }
        self.keep_to_map_seats()?;
        self.keep_spectator_row()?;
        self.keep_players_on_teams().map(|_| ())
    }

    /// The team a player or AI takes in a VERA room with Teams Off: the
    /// mode's default, no team unless the mode must ally.
    pub fn network_default_team(&self) -> LaunchTeam {
        self.network_setup()
            .map_or(LaunchTeam::None, |launch| mode_default_team(&launch.mode))
    }

    /// Whether a VERA room seats more people than its map has starts: with
    /// Teams set, in a mode whose players may share a start (every mode with
    /// teams), a team's people share its bases where the map runs out of
    /// starts (`teams::team_starts`), so the room's Max players, not its
    /// map, bounds who plays and no team is ever full. Its rows past the
    /// map's seats then seat people and AI too ([`Self::network_ai_seat`]).
    pub fn network_shares_bases(&self) -> bool {
        self.network_teams().is_some()
            && self
                .network_setup()
                .is_some_and(crate::skirmish_launch::SkirmishLaunchSession::shares_bases)
    }

    /// Rows still in play after changing Teams or the map. A controller
    /// follows its lower-numbered leader. Inside the map's normal rows,
    /// each such controller frees a start for one more human army or AI.
    fn retained_player_rows(&self) -> [bool; NETWORK_PLAYER_SLOT_COUNT] {
        let seats = usize::from(self.network_player_row_limit());
        let mut keep = std::array::from_fn(|row| row < seats);
        if self.network_shares_bases() {
            return [true; NETWORK_PLAYER_SLOT_COUNT];
        }
        let Some(launch) = self.network_setup() else {
            return keep;
        };
        if self.campaign_room().is_some() || launch.mode.class.uses_cooperative_setup() {
            return keep;
        }
        let mut leaders = [None; NETWORK_PLAYER_SLOT_COUNT];
        for (_, human, leader) in launch.humans_with_house_leaders() {
            if !human.is_observer()
                && let Some(row) = human.raw_slot_index
            {
                leaders[usize::from(row)] = launch.humans[leader].raw_slot_index;
            }
        }
        for ai in &launch.opponents {
            leaders[usize::from(ai.raw_slot_index)] = Some(ai.raw_slot_index);
        }
        let mut spare = 0;
        let mut armies = 0;
        for (row, leader) in leaders.into_iter().enumerate() {
            let Some(leader) = leader.map(usize::from) else {
                continue;
            };
            if leader != row {
                keep[row] = keep[leader];
                if row < seats {
                    spare += 1;
                }
            } else if row >= seats && spare > 0 {
                keep[row] = true;
                spare -= 1;
            }
            if row == leader && keep[row] {
                armies += 1;
            }
        }
        // A host who started out watching may now be playing elsewhere.
        // If every seat still needs a start, the extra observer row put
        // us one over the map's capacity. Drop the last computer first,
        // otherwise keep the host's army and move the last guest army
        // to the spectators with all its controllers.
        if armies == seats && self.dedicated_host_row(seats as u8) {
            let host = launch
                .local_player()
                .raw_slot_index
                .and_then(|row| leaders[usize::from(row)]);
            let displaced = launch
                .opponents
                .iter()
                .map(|ai| ai.raw_slot_index)
                .filter(|&row| keep[usize::from(row)])
                .max()
                .or_else(|| {
                    launch.humans.iter().rev().find_map(|human| {
                        let row = human.raw_slot_index?;
                        let index = usize::from(row);
                        (keep[index] && leaders[index] == Some(row) && Some(row) != host)
                            .then_some(row)
                    })
                });
            if let Some(displaced) = displaced {
                for (seat, leader) in keep.iter_mut().zip(leaders) {
                    if leader == Some(displaced) {
                        *seat = false;
                    }
                }
            }
        }
        keep
    }

    /// A player without a start watches, where spectators are allowed.
    /// Return the kept rows so the map change also preserves those seats.
    pub(super) fn keep_to_map_seats(
        &mut self,
    ) -> anyhow::Result<[bool; NETWORK_PLAYER_SLOT_COUNT]> {
        if !self.host || !self.network_several_observers() {
            return Ok([false; NETWORK_PLAYER_SLOT_COUNT]);
        }
        let keep = self.retained_player_rows();
        let gone: Vec<u8> = self
            .network_setup()
            .into_iter()
            .flat_map(|launch| &launch.opponents)
            .map(|ai| ai.raw_slot_index)
            .filter(|row| !keep[usize::from(*row)])
            .collect();
        for row in gone {
            self.set_network_row_kind(row, NetworkRowKind::Open)?;
        }
        if self.network_observer_row().is_none() {
            return Ok(keep);
        }
        let launch = self.editable_network_setup()?;
        for human in &mut launch.humans {
            if human
                .raw_slot_index
                .is_some_and(|row| !keep[usize::from(row)])
            {
                human.set_observer(true);
                human.slot.start_position = crate::skirmish_launch::LaunchStartPosition::Auto;
            }
        }
        Ok(keep)
    }

    /// The players on `team`: its seated people and AI.
    pub fn network_team_players(&self, team: u8) -> usize {
        let Some(launch) = self.network_setup() else {
            return 0;
        };
        let team = LaunchTeam::Team(team);
        let people = launch.humans.iter().filter(|human| {
            human.raw_slot_index.is_some() && !human.is_observer() && human.slot.team == team
        });
        people.count() + launch.opponents.iter().filter(|ai| ai.team == team).count()
    }

    /// A guest's own seat and team pick in a VERA room with Teams set. A
    /// person plays only on a team: one asking to play on none watches
    /// instead, while a spectator row is open. No team or a team past the
    /// room's count leaves it where it is, and a spectator taking a seat
    /// then joins the team with the fewest players.
    /// With Teams Off the room is free-for-all and nobody picks a team: a
    /// pick keeps the mode's default ([`Self::network_default_team`]).
    /// The host's moves (`service::move_player`) skip this. Returns whether it
    /// changed the pick, so the host republishes the room and the guest's own
    /// row shows its place again.
    pub fn admit_network_team(
        &self,
        index: usize,
        choices: &mut SkirmishLocalSlot,
        observer: &mut bool,
    ) -> bool {
        let Some(teams) = self.network_teams() else {
            if !self.network_team_room() {
                return false;
            }
            let default = self.network_default_team();
            return std::mem::replace(&mut choices.team, default) != default;
        };
        let Some(human) = self
            .network_setup()
            .and_then(|launch| launch.humans.get(index))
        else {
            return false;
        };
        if !*observer
            && choices.team == LaunchTeam::None
            && (human.is_observer() || self.network_free_row(true).is_some())
        {
            *observer = true;
            return true;
        }
        let seated = !human.is_observer();
        let picked = choices.team;
        if !matches!(picked, LaunchTeam::Team(team) if team < teams) {
            choices.team = if seated {
                human.slot.team
            } else {
                LaunchTeam::None
            };
        }
        choices.team != picked
    }

    /// A VERA room with Teams set keeps every seated player, person or AI,
    /// on one of its teams: in row order, one on no team or past the count
    /// joins the team with the fewest players, the first on a tie. Only the
    /// host seats players. Returns whether anyone moved.
    pub(super) fn keep_players_on_teams(&mut self) -> anyhow::Result<bool> {
        if !self.host {
            return Ok(false);
        }
        let Some(teams) = self.network_teams() else {
            return Ok(false);
        };
        // A count outside the room's own range is not a room to seat: it is
        // Teams Off, and the room keeps its teams as they are.
        if !crate::skirmish_launch::ROOM_TEAMS.contains(&teams) {
            return Ok(false);
        }
        let launch = self.editable_network_setup()?;
        let on_team = |team: LaunchTeam| match team {
            LaunchTeam::Team(team) if team < teams => Some(usize::from(team)),
            _ => None,
        };
        let mut players = vec![0usize; usize::from(teams)];
        let seated = launch
            .humans
            .iter()
            .filter(|human| human.raw_slot_index.is_some() && !human.is_observer())
            .map(|human| human.slot.team);
        for team in seated
            .chain(launch.opponents.iter().map(|ai| ai.team))
            .filter_map(on_team)
        {
            players[team] += 1;
        }
        let mut moved = false;
        for row in 0..NETWORK_PLAYER_SLOT_COUNT as u8 {
            let team = if let Some(human) = launch
                .humans
                .iter_mut()
                .find(|human| human.raw_slot_index == Some(row) && !human.is_observer())
            {
                &mut human.slot.team
            } else if let Some(ai) = launch
                .opponents
                .iter_mut()
                .find(|ai| ai.raw_slot_index == row)
            {
                &mut ai.team
            } else {
                continue;
            };
            if on_team(*team).is_some() {
                continue;
            }
            let smallest = (0..players.len())
                .min_by_key(|team| players[*team])
                .expect("a room has two teams or more");
            *team = LaunchTeam::Team(smallest as u8);
            players[smallest] += 1;
            moved = true;
        }
        Ok(moved)
    }

    /// The host's Team Starts and Team Colors in a VERA room with Teams
    /// set: a start or a colour for each row named, a person's or an AI's.
    pub fn set_network_seat_picks(
        &mut self,
        picks: &[(u8, SeatPick)],
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.host, "only the host gives out starts and colours");
        let launch = self.editable_network_setup()?;
        for &(row, pick) in picks {
            let (start, color, random) = if let Some(human) = launch
                .humans
                .iter_mut()
                .find(|human| human.raw_slot_index == Some(row) && !human.is_observer())
            {
                let slot = &mut human.slot;
                (
                    &mut slot.start_position,
                    &mut slot.color_index,
                    &mut slot.color_random,
                )
            } else if let Some(ai) = launch
                .opponents
                .iter_mut()
                .find(|ai| ai.raw_slot_index == row)
            {
                (
                    &mut ai.start_position,
                    &mut ai.color_index,
                    &mut ai.color_random,
                )
            } else {
                anyhow::bail!("row {row} has no player");
            };
            match pick {
                SeatPick::Start(pick) => *start = pick,
                SeatPick::Color(pick) => (*color, *random) = (pick, false),
            }
        }
        Ok(())
    }

    /// A VERA room lets no one else in: it holds its host's Max players,
    /// or its people and AI take all thirty rows.
    pub fn network_room_full(&self) -> bool {
        match self.network.as_ref().map(|network| &network.phase) {
            Some(NetworkPhase::Setup {
                launch,
                people_limit,
                several_observers: true,
                ..
            }) => {
                launch.humans.len() >= usize::from(*people_limit)
                    || launch.humans.len() + launch.opponents.len() >= NETWORK_PLAYER_SLOT_COUNT
            }
            _ => false,
        }
    }

    /// A VERA room's Max players, players and spectators together, which
    /// its host sets in the team bar's Room size.
    pub fn network_people_limit(&self) -> Option<u8> {
        match self.network.as_ref().map(|network| &network.phase) {
            Some(NetworkPhase::Setup {
                people_limit,
                several_observers: true,
                ..
            }) => Some(*people_limit),
            _ => None,
        }
    }

    /// Whether later arrivals may watch in a VERA room: its host allowed
    /// spectators at Create Game and its mode keeps an observer row.
    fn network_spectators_welcome(&self) -> bool {
        matches!(
            self.network.as_ref().map(|network| &network.phase),
            Some(NetworkPhase::Setup {
                observer_row: Some(_),
                open_spectators: true,
                several_observers: true,
                ..
            })
        )
    }

    /// The most people a VERA room takes, the join limit its host gives the
    /// online lobby. Count only the places a newcomer can take, including
    /// a replaceable AI ([`Self::free_network_seat_for_newcomer`]).
    pub fn network_people_capacity(&self) -> Option<i32> {
        let Some(NetworkPhase::Setup {
            launch,
            people_limit,
            several_observers: true,
            ..
        }) = self.network.as_ref().map(|network| &network.phase)
        else {
            return None;
        };
        let limit = i32::from(*people_limit);
        if let Some(campaign) = self.campaign_room() {
            // Campaign joins take open player rows only. The previous
            // map's observer preference must not advertise spectator seats.
            let open = self.network_open_player_rows().count();
            return Some(
                limit
                    .min(i32::from(campaign.player_limit()))
                    .min((launch.humans.len() + open) as i32),
            );
        }
        if self.network_spectators_welcome() {
            // Spectators can fill spare rows beyond the map, but not
            // player seats closed by the host. Count each extra row
            // once even when a player can also share a base there.
            let first_extra = self.network_player_row_limit();
            let reserved = self.reserved_spectator_vacancy(first_extra);
            let players = self
                .network_open_player_rows()
                .take_while(|&row| row < first_extra && Some(row) != reserved)
                .count();
            let spectators = usize::from(reserved.is_some())
                + (first_extra..NETWORK_PLAYER_SLOT_COUNT as u8)
                    .filter(|&row| self.unoccupied_extra_row(row))
                    .count();
            let places = launch.humans.len() + players + spectators + launch.opponents.len();
            let rows = NETWORK_PLAYER_SLOT_COUNT.saturating_sub(launch.opponents.len());
            return Some(limit.min(rows.min(places) as i32));
        }
        // A newcomer can replace an AI in any row, even past the map's
        // numbered seats when people are sharing a start.
        let seats = self.network_open_player_rows().count() + launch.opponents.len();
        Some(limit.min((launch.humans.len() + seats) as i32))
    }

    /// The seat a newcomer to a VERA room under its host's Max players gets
    /// when every seat is taken: the AI's on the last row. AI never fill a
    /// VERA room.
    pub fn network_newcomer_ai_seat(&self) -> Option<u8> {
        // In a room with teams the newcomer watches first.
        let watches = self.network_team_room() && self.network_free_row(true).is_some();
        if !self.host || self.campaign_room().is_some() || watches {
            return None;
        }
        let launch = self.network_setup()?;
        if launch.humans.len() >= usize::from(self.network_people_limit()?)
            // A kicked guest still owns an admission until departure.
            // Filling its former row can leave more entries than slots.
            || launch.humans.len() + launch.opponents.len() > NETWORK_PLAYER_SLOT_COUNT
            || !self.network_no_open_player_row()
        {
            return None;
        }
        launch.opponents.iter().map(|ai| ai.raw_slot_index).max()
    }

    /// Frees [`Self::network_newcomer_ai_seat`] for the newcomer as the
    /// host's Remove does ([`Self::choose_network_row_kind`]), and returns it.
    pub fn free_network_seat_for_newcomer(&mut self) -> anyhow::Result<Option<u8>> {
        let Some(row) = self.network_newcomer_ai_seat() else {
            return Ok(None);
        };
        self.choose_network_row_kind(row, NetworkRowKind::Open)?;
        Ok(Some(row))
    }

    /// The host's own Player choice for a row (`0x005EC9F0`), after which a
    /// VERA room places its open spectator row again. In a VERA room an AI
    /// whose difficulty changes keeps its team, so it stays in its team box:
    /// `0x005EC9F0` resets every choice of the new AI, the team too.
    pub fn choose_network_row_kind(
        &mut self,
        row: u8,
        kind: NetworkRowKind,
    ) -> anyhow::Result<Option<crate::skirmish_launch::SkirmishHumanSlot>> {
        let kept_team = (matches!(kind, NetworkRowKind::Ai(_))
            && self.network_several_observers()
            && self.network_display_ai(row).is_some())
        .then(|| self.network_row_choices(row).map(|slot| slot.team))
        .flatten();
        let removed = self.set_network_row_kind(row, kind)?;
        if let Some(team) = kept_team
            && let Some(mut slot) = self.network_row_choices(row)
        {
            slot.team = team;
            self.set_network_row_choices(row, slot)?;
        }
        self.keep_spectator_row()?;
        self.keep_players_on_teams()?;
        Ok(removed)
    }

    /// Rows beyond the map's seats are normally Closed. They can hold a
    /// spectator or an extra controller unless a join already reserved one.
    pub(super) fn unoccupied_extra_row(&self, row: u8) -> bool {
        self.network_vacancy(row)
            .is_some_and(|vacancy| vacancy != NetworkVacancy::Waiting)
    }

    /// The extra row for a watching host is still available for watching
    /// after the host starts playing. Prefer the last unused row so ordinary
    /// player choices can still start at zero.
    fn host_spectator_gap(&self, first: u8) -> Option<u8> {
        if !self.dedicated_host_row(first)
            || self.network_setup()?.humans.iter().any(|human| {
                human.is_observer() && human.raw_slot_index.is_some_and(|row| row < first)
            })
        {
            return None;
        }
        (0..first).rev().find(|&row| {
            matches!(
                self.network_vacancy(row),
                Some(NetworkVacancy::Open | NetworkVacancy::OpenObserver)
            )
        })
    }

    /// Keep a single spectator row open, preferring the host's extra row.
    pub(super) fn keep_spectator_row(&mut self) -> anyhow::Result<()> {
        if !self.host || !self.network_several_observers() {
            return Ok(());
        }
        let players = self.network_player_row_limit();
        let rows = NETWORK_PLAYER_SLOT_COUNT as u8;
        let spare = if !self.network_spectators_welcome() {
            None
        } else if let Some(gap) = self.host_spectator_gap(players) {
            Some(gap)
        } else {
            // Prefer appending after everyone already seated, including
            // AI sharing a base. If there is no space there, reuse a gap
            // without moving anyone or taking a pending join's row.
            let after = (players..rows)
                .rfind(|&row| self.network_vacancy(row).is_none())
                .map_or(players, |row| row + 1);
            (after..rows)
                .chain(players..after)
                .find(|&row| self.unoccupied_extra_row(row))
        };
        for row in 0..rows {
            let kind = match self.network_vacancy(row) {
                Some(NetworkVacancy::Waiting) | None => continue,
                Some(_) if Some(row) == spare => NetworkRowKind::OpenObserver,
                Some(NetworkVacancy::OpenObserver) if row < players => NetworkRowKind::Open,
                Some(_) if row < players => continue,
                Some(_) => NetworkRowKind::Closed,
            };
            self.set_network_row_kind(row, kind)?;
        }
        Ok(())
    }

    /// The rows the host's profile keeps (`0x005ED400`). A VERA room's
    /// spectator rows are kept as the Open rows a native room hides past its
    /// players, so a later map's players find them open.
    pub fn network_remembered_vacancies(
        &self,
    ) -> [Option<NetworkVacancy>; NETWORK_PLAYER_SLOT_COUNT] {
        let spectators = if self.network_several_observers() {
            self.network_player_row_limit()
        } else {
            NETWORK_PLAYER_SLOT_COUNT as u8
        };
        std::array::from_fn(|row| match self.network_vacancy(row as u8) {
            Some(NetworkVacancy::Closed | NetworkVacancy::OpenObserver)
                if row as u8 >= spectators =>
            {
                Some(NetworkVacancy::Open)
            }
            vacancy => vacancy,
        })
    }
}

impl MatchSession {
    /// min(`[0xA8B548]`, `[0xA8BB0C]`), the row count the WOL slot tests
    /// scan. `[0xA8B548]` is written once, by `Init_Game` (`0x0052CA7C`),
    /// from Rules+0x14D0 while it still holds the constructor's 8
    /// (`0x00667331`): `[Maximums] Players` is read only by the later
    /// scenario reset (`0x00668A11`). `[0xA8BB0C]` is the options' raw
    /// capacity, 8 before any (`0x7A5890`); the WOL row limit 6 is not in it.
    /// RESIDUAL: a host's own map selection does not set the metadata yet,
    /// so a host reads 8.
    fn network_slot_test_rows(&self) -> i32 {
        if let Some(room) = self.campaign_room() {
            return i32::from(room.player_limit());
        }
        let maximum_players = if self
            .network_setup_capacity()
            .is_some_and(|capacity| capacity > 8)
        {
            NETWORK_PLAYER_SLOT_COUNT as i32
        } else {
            8
        };
        let raw = self.network_map_metadata().map_or_else(
            || {
                if maximum_players > 8 {
                    self.network_setup_capacity().unwrap_or(8)
                } else {
                    8
                }
            },
            |metadata| metadata.player_capacity,
        );
        maximum_players.min(raw)
    }

    /// The rows that admit players: the map's capacity, plus the host's
    /// observer row when the room has one more.
    ///
    /// A VERA room, and an extended room of a map with more starts than the
    /// native eight rows, seat as many players as their map has starts, and
    /// the host's own observer row is one more row beside them. A native
    /// room follows `0x005EC4A3..0x005EC4EF`: the host's observer row adds
    /// a row when the row limit was skipped or the capacity is under it (a
    /// WOL limit under six counts one more). The room list reads this same
    /// number (`shell_network_setup::view::room_listing`), so a row the room
    /// hands out is a row the list shows.
    pub fn network_player_row_limit(&self) -> u8 {
        let Some(capacity) = self.network_setup_capacity() else {
            return 0;
        };
        let allocation = if capacity > 8 || self.network_several_observers() {
            NETWORK_PLAYER_SLOT_COUNT as i32
        } else {
            8
        };
        let extra = if self.network_several_observers() || capacity > 8 {
            i32::from(self.network_observer_row() == Some(0) && capacity < allocation)
        } else {
            i32::from(self.network_host_extra_row(capacity))
        };
        capacity.saturating_add(extra).clamp(0, allocation) as u8
    }

    /// Whether native gives the room one row more for the host's observer
    /// row (`0x005EC4A3..0x005EC4EF`), for the room's mode and capacity.
    /// The host watches from row 0 (`open_host_setup`), so that row is what
    /// marks the host as the observer, for the host and for every guest the
    /// room publishes it to.
    fn network_host_extra_row(&self, capacity: i32) -> bool {
        if self.network_observer_row() != Some(0) {
            return false;
        }
        let Some(network) = self.network.as_ref() else {
            return false;
        };
        let Some(launch) = self.network_setup() else {
            return false;
        };
        host_extra_row(
            network.return_context.session_mode(),
            network.room,
            &launch.mode,
            capacity,
        )
    }

    /// `0x005E9510`: no Open player row, including the host-observer row0
    /// exception. Apply the same admitted row range as the actual allocator,
    /// a room sharing bases' spare rows too.
    pub fn network_no_open_player_row(&self) -> bool {
        self.network_setup().is_some() && self.network_free_row(false).is_none()
    }

    /// `0x005E9240`'s row for a new node: the first Open row for a player,
    /// the first open observer row for an observer, over all eight rows
    /// (all thirty in VERA's rooms, whose spectator rows follow the players).
    /// A room sharing bases then seats a player in a spare row past the
    /// map's seats ([`Self::network_open_player_rows`]).
    pub fn network_free_row(&self, observer: bool) -> Option<u8> {
        if !observer {
            return self.network_open_player_rows().next();
        }
        let rows = if self.network_several_observers() {
            NETWORK_PLAYER_SLOT_COUNT as u8
        } else {
            self.network_setup_capacity()
                .unwrap_or(0)
                .max(8)
                .max(
                    self.network_observer_row()
                        .map_or(0, |row| i32::from(row) + 1),
                )
                .min(NETWORK_PLAYER_SLOT_COUNT as i32) as u8
        };
        (0..rows).find(|row| self.network_vacancy(*row) == Some(NetworkVacancy::OpenObserver))
    }

    /// Add AI uses the same free rows as a joining player. With Teams off,
    /// a shared human start leaves a separate start for the AI.
    pub fn network_ai_seat(&self) -> Option<u8> {
        self.network_free_row(false)
    }

    /// Extra controllers use rows but no extra map starts. Numbered teams
    /// can also share their bases when no explicit start was picked.
    fn shared_start_rows(&self) -> usize {
        if !self.network_several_observers() || self.campaign_room().is_some() {
            return 0;
        }
        self.network_setup().map_or(0, |launch| {
            launch
                .humans
                .iter()
                .filter(|human| !human.is_observer())
                .count()
                - launch.human_start_owners().count()
        })
    }

    fn open_map_rows(&self, first: u8) -> impl Iterator<Item = u8> + '_ {
        (0..first).filter(|&row| self.network_vacancy(row) == Some(NetworkVacancy::Open))
    }

    fn dedicated_host_row(&self, first: u8) -> bool {
        self.network_setup_capacity()
            .is_some_and(|capacity| capacity < i32::from(first))
    }

    fn reserved_spectator_vacancy(&self, first: u8) -> Option<u8> {
        if !self.network_several_observers() || !self.dedicated_host_row(first) {
            return None;
        }
        (0..first).find(|&row| self.network_vacancy(row) == Some(NetworkVacancy::OpenObserver))
    }

    /// Keep the sign. An extra controller can still be using a start
    /// after its partner changes starts. Freeing one more player row
    /// can then leave no spare start at all.
    fn spare_starts(&self, first: u8) -> i32 {
        let rows = NETWORK_PLAYER_SLOT_COUNT as u8;
        if self.campaign_room().is_some() || !self.network_several_observers() {
            return self.open_map_rows(first).count() as i32;
        }
        if self.network_shares_bases() {
            return i32::from(rows);
        }
        let used = (first..rows)
            .filter(|&row| !self.unoccupied_extra_row(row) && !self.network_row_for_observer(row))
            .count();
        // The host keeps the same row numbering after switching from
        // watching to playing. If row zero opens or hosts another player,
        // it still cannot add a start to the map.
        let extra = self.dedicated_host_row(first)
            && !(0..first).any(|row| self.network_row_for_observer(row));
        (self.open_map_rows(first).count() + self.shared_start_rows()) as i32
            - used as i32
            - i32::from(extra)
    }

    /// The current spectators who can play, by row. With a spare start
    /// any watcher can play, even when all rows are occupied. Otherwise
    /// only a watcher already on a playable seat can join in place.
    /// A dedicated host observer row supplies no start.
    pub fn network_playable_spectator_rows(&self) -> std::ops::Range<u8> {
        let first = self.network_player_row_limit();
        let starts = self.spare_starts(first);
        if starts > 0 {
            return 0..NETWORK_PLAYER_SLOT_COUNT as u8;
        }
        let Some(launch) = self.network_setup() else {
            return 0..0;
        };
        if !self.network_several_observers()
            || self.campaign_room().is_some()
            || !launch.mode.class.policy().observers_allowed
        {
            return 0..0;
        }
        let seats = 0..first;
        // Several spectators can occupy player rows. One extra army
        // may use one of those starts without consuming them all.
        let watching = launch
            .humans
            .iter()
            .filter(|human| {
                human.is_observer() && human.raw_slot_index.is_some_and(|row| seats.contains(&row))
            })
            .count();
        if starts + watching as i32 > i32::from(self.dedicated_host_row(first)) {
            seats
        } else {
            0..0
        }
    }

    /// Both the advertised limit and the allocator use this order.
    fn network_open_player_rows(&self) -> impl Iterator<Item = u8> + '_ {
        let rows = NETWORK_PLAYER_SLOT_COUNT as u8;
        let first = self.network_player_row_limit();
        self.open_map_rows(first)
            .chain(self.reserved_spectator_vacancy(first))
            .chain((first..rows).filter(move |&row| self.unoccupied_extra_row(row)))
            .take(self.spare_starts(first).max(0) as usize)
    }

    /// A joining node's row and role: [`Self::network_free_row`] for what it
    /// asked. In a VERA room a player who finds every seat taken watches
    /// while a spectator row is open, and one asking to watch where no
    /// spectator row is open takes a free seat. In one with Teams set
    /// everyone comes in watching, while a spectator row is open, and takes a
    /// seat with a team header's Join ([`Self::admit_network_team`]); with
    /// Teams Off the room is free-for-all and seats them as gamemd does.
    pub fn network_join_row(&self, observer: bool) -> Option<(u8, bool)> {
        if self.network_room_full() {
            return None;
        }
        if self.campaign_room().is_some() {
            if observer {
                return None;
            }
            let playing = self
                .network_setup()?
                .humans
                .iter()
                .filter(|human| !human.is_observer())
                .count();
            if playing >= usize::from(self.campaign_room()?.player_limit()) {
                return None;
            }
            return self
                .network_open_player_rows()
                .next()
                .map(|row| (row, false));
        }
        let observer = observer || self.network_teams().is_some();
        let other = || {
            self.network_several_observers()
                .then(|| self.network_free_row(!observer))
                .flatten()
                .map(|row| (row, !observer))
        };
        self.network_free_row(observer)
            .map(|row| (row, observer))
            .or_else(other)
    }

    /// `0x005E95E0`: the nodes, less an observer on the observer row (every
    /// observer in VERA's rooms), are more than
    /// [`Self::network_slot_test_rows`]. A room sharing bases seats more.
    pub fn network_over_capacity(&self) -> bool {
        let Some(launch) = self.network_setup() else {
            return false;
        };
        if self.network_shares_bases() {
            return false;
        }
        let limit = self.network_slot_test_rows() + self.shared_start_rows() as i32;
        let observer_row = self.network_observer_row();
        let several = self.network_several_observers();
        let observers = launch
            .humans
            .iter()
            .filter(|human| {
                human.is_observer() && (several || human.raw_slot_index == observer_row)
            })
            .count();
        launch.humans.len() as i32 - observers as i32 > limit
    }
}
