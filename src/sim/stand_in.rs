//! VERA: the computer plays a player's House in their place, until a person
//! takes it back.
//!
//! A player who leaves while their team plays on, or who hands their own base
//! over, leaves a House full of buildings and units. The computer plays it on
//! as it stands ([`Simulation::computer_takes_house`]): it is a computer's
//! House in every rule, at the AI level it was given. It stays the player's in
//! what the computer has no part in ([`HouseState::is_player_seat`]): the map
//! they explored, their alliances and their place among the players.
//!
//! An online match plays on without a player who drops out, and lets them come
//! back for a while. The match itself can't tell who that is: what a game sees
//! of the others' connections is its own. So every player's game says now and
//! then, in an order like any other, that its player is here
//! ([`Command::Presence`]). Those orders reach every game at the same frame,
//! and what follows from them is the same everywhere: the computer plays on
//! for a player who gave no sign for [`SILENT_SECONDS`], or said that they
//! leave for now ([`Simulation::play_on_for_absent_players`]), and stops when
//! they give one again ([`Simulation::hear_player`]). Only one who left for
//! good, or is taken out of the match, loses their place.
//!
//! gamemd does the same for a player who leaves a modem game, and this follows
//! its order: the House loses its person, gets the highest IQ and the name
//! Computer, its unfinished builds are refunded, and it plans a base around
//! its Construction Yard in which the buildings that stand count as built.
//! Its walls stay. Three things differ. Each building fills one entry of the
//! plan, where gamemd gives every entry of a type the same building and so
//! never builds a second one. The computer repairs the buildings it finds, as
//! it does its own, where gamemd leaves them to burn. And the other computers
//! don't turn on the House's team, as they would on any new computer's
//! enemies.
//!
//! A computer that can't go on sells its base and throws all it has into one
//! last attack. It never does so with a base its player may come back to
//! ([`HouseState::player_may_return`]). For a refinery or a miner it sells what
//! that base can do without, if that pays for it, and otherwise it holds out.
//!
//! [`HouseState::is_player_seat`]: crate::sim::house_state::HouseState::is_player_seat

use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::command::{self, Command, HouseController};
use crate::sim::house_state::{HouseDifficulty, HouseState, HouseUiName};
use crate::sim::intern::InternedId;
use crate::sim::world::{FrameEffects, LifecycleOutput, Simulation, command_sender};
pub use crate::skirmish_launch::AiDifficulty;

/// The computer that plays a leaver's base on for their team: VERA AI, which
/// plays by a player's own prices and rules, so the team neither gains nor
/// loses by the change. The extra ore it gets as an opponent, it doesn't get
/// here (`effective_purifier_count`).
const LEAVERS_LEVEL: AiDifficulty = AiDifficulty::Vera;

/// How often a player's game says that they are here, in seconds of play.
const SIGN_SECONDS: u32 = 3;

/// How long a match waits for a player's next sign before the computer plays
/// on for them: well past a short loss of the connection, which the game makes
/// up for by itself.
const SILENT_SECONDS: u32 = 30;

/// How close behind the match a returning game must be for its player to get
/// their base back. Until then it still shows them the past.
const CAUGHT_UP_SECONDS: u32 = 3;

/// Who plays a House from now on ([`LifecycleOutput::HouseHandedOver`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayedBy {
    /// Its player, again.
    Player,
    /// The computer: its player left, or handed it over.
    Computer,
    /// The computer, until its player is back.
    ComputerUntilBack,
}

/// The player the computer stands in for, kept on their House.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StandIn {
    player_name: HouseUiName,
    difficulty: HouseDifficulty,
    player_left: bool,
}

impl StandIn {
    pub(crate) const fn new(
        player_name: HouseUiName,
        difficulty: HouseDifficulty,
        player_left: bool,
    ) -> Self {
        Self {
            player_name,
            difficulty,
            player_left,
        }
    }

    /// The name the House goes by when a person plays it.
    pub const fn player_name(&self) -> &HouseUiName {
        &self.player_name
    }

    /// The difficulty the House had with its player.
    pub const fn difficulty(&self) -> HouseDifficulty {
        self.difficulty
    }

    /// Whether the player left the match, rather than looking on.
    pub const fn player_left(&self) -> bool {
        self.player_left
    }

    pub(crate) const fn mark_player_left(&mut self) {
        self.player_left = true;
    }

    pub(crate) fn into_player_name(self) -> HouseUiName {
        self.player_name
    }
}

impl HouseState {
    /// The AI level the computer plays this House at in its player's place;
    /// `None` when no computer stands in.
    pub fn stand_in_level(&self) -> Option<AiDifficulty> {
        self.stand_in()?;
        Some(match (self.ai_profile(), self.difficulty()) {
            (AiProfile::Adaptive | AiProfile::Vera, _) => AiDifficulty::Vera,
            (AiProfile::Original, HouseDifficulty::Hard) => AiDifficulty::Hard,
            (AiProfile::Original, HouseDifficulty::Normal) => AiDifficulty::Normal,
            (AiProfile::Original, HouseDifficulty::Easy) => AiDifficulty::Easy,
        })
    }
}

/// What a player who looks on while the computer plays their House still
/// decides: the game's speed and options, leaving, and playing it again. An
/// online match also takes a player who stayed away out of it under their own
/// name.
pub(crate) const fn player_still_sends(opcode: u8) -> bool {
    matches!(
        opcode,
        command::OPTIONS_OPCODE
            | command::GAME_SPEED_OPCODE
            | command::EXIT_OPCODE
            | command::DESTRUCT_OPCODE
            | command::REMOVE_PLAYER_OPCODE
            | command::VERA_HAND_OVER_OPCODE
            | command::VERA_PRESENCE_OPCODE
    )
}

/// [`player_still_sends`] before an order is encoded, so that nothing answers
/// one the match would drop. What they select is theirs as well.
pub(crate) fn player_still_gives(order: &Command) -> bool {
    match order {
        Command::SynchronizedRecord { record } => player_still_sends(record.opcode()),
        Command::OpenOptions
        | Command::LiveGameSpeed { .. }
        | Command::ExitMatch
        | Command::Destruct
        | Command::HandOver { .. }
        | Command::Presence { .. } => true,
        order => order.uses_frame_ingress(),
    }
}

/// A building, or an upgrade installed in one, the computer finds standing.
struct Standing {
    /// BuildingType registry index, as the plan's entries name a type.
    kind: i32,
    /// The building's cell, or the upgraded building's.
    cell: u32,
    /// Whether it may fill one of the plan's open places for a defense.
    defense: bool,
    /// The upgrade that arms it, when it is a wall tower.
    mounted: Option<i32>,
}

impl Standing {
    /// The plan entry it fills.
    const fn entry(&self) -> BasePlanNode {
        BasePlanNode {
            type_or_control: self.kind,
            packed_cell: self.cell,
            filled: true,
            retry_count: 0,
        }
    }
}

impl Simulation {
    /// VERA's hand-over order: `sender` lets `controller` play `house`. A
    /// player hands over their own base only, to the computer at any level and
    /// back. False when nothing changes hands.
    ///
    /// Not in a network game, where the match itself hands over the bases of
    /// players who are away.
    pub(crate) fn hand_house_over(
        &mut self,
        sender: InternedId,
        house: InternedId,
        controller: HouseController,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if sender != house
            || !self.session.is_offline_skirmish()
            || self.session.is_observer_house(house)
        {
            return false;
        }
        let handed_over = match controller {
            HouseController::Player => self.player_takes_house(house, rules, effects),
            HouseController::Computer { level } => {
                let Some(level) = AiDifficulty::from_seat_code(i32::from(level)) else {
                    return false;
                };
                // Another level starts afresh, from the base as it now stands.
                self.player_takes_house(house, rules, effects);
                self.computer_takes_house(house, level, false, rules, effects)
            }
        };
        if handed_over {
            let now = match controller {
                HouseController::Player => PlayedBy::Player,
                HouseController::Computer { .. } => PlayedBy::Computer,
            };
            self.tell_who_plays(house, now);
        }
        handed_over
    }

    fn tell_who_plays(&mut self, owner: InternedId, now: PlayedBy) {
        self.lifecycle_outputs
            .emit(LifecycleOutput::HouseHandedOver { owner, now });
    }

    /// `owner`'s player left the match, or lost their connection for good:
    /// with VERA's Computer Takeover on, the computer plays their base on for
    /// a teammate who still plays, as it may have done while they were away.
    /// False when the base should go instead.
    pub(crate) fn computer_takes_over_from_leaver(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(house) = self.houses.get_mut(&owner) else {
            return false;
        };
        if house.stand_in().is_some() {
            // One the other side has beaten meanwhile is gone already.
            let waited_for =
                house.player_may_return() && !house.is_defeated() && !house.is_to_die();
            house.mark_stand_in_player_left();
            if !waited_for {
                return true;
            }
            let kept = self.has_present_teammate(owner, |teammate| !teammate.is_defeated());
            if kept {
                // Nobody has to wait for them any more.
                self.tell_who_plays(owner, PlayedBy::Computer);
            }
            return kept;
        }
        let taken_over = self.computer_would_take_over(owner)
            && self.computer_takes_house(owner, LEAVERS_LEVEL, true, rules, effects);
        if taken_over {
            self.tell_who_plays(owner, PlayedBy::Computer);
        }
        taken_over
    }

    /// Whether this match goes by its players' signs: with VERA's Computer
    /// Takeover on, once the battle has begun.
    fn goes_by_signs(&self) -> bool {
        self.session.computer_takeover() && !self.dropship_phase_active()
    }

    /// The House whose player this machine's game gives signs for, one every
    /// [`Self::sign_frames`]; `None` where the match doesn't go by them.
    pub fn signing_house(&self) -> Option<InternedId> {
        if !self.goes_by_signs() || self.session.watcher() {
            return None;
        }
        let house = self.session.current_house()?;
        self.houses
            .get(&house)
            .is_some_and(HouseState::is_player_seat)
            .then_some(house)
    }

    /// Whether the player at this machine could leave the match for now and
    /// come back: the computer, or whoever shares their base, would play it
    /// until then, and somebody else is there to play on. A match ends with
    /// the last person who leaves it, even while others are away.
    pub fn local_player_may_come_back(&self) -> bool {
        self.signing_house().is_some_and(|owner| {
            let house = &self.houses[&owner];
            !house.is_defeated()
                && !house.is_to_die()
                && !self.session.is_observer_house(owner)
                && (self.others_play_local_base()
                    || self.houses.in_order().any(|other| {
                        other.name() != owner && other.is_human() && !other.left_game()
                    }))
        })
    }

    /// Whether somebody who shares the base of the player at this machine is
    /// here to play it on.
    pub fn others_play_local_base(&self) -> bool {
        self.session.current_house().is_some_and(|owner| {
            let own = command_sender(&self.session, &self.houses, owner);
            self.players_here(owner).any(|player| Some(player) != own)
        })
    }

    /// Whether the match has let the player at this machine go, who leaves it
    /// for now: it knows that they do, or they have lost their base.
    pub fn local_player_let_go(&self) -> bool {
        let Some(owner) = self.session.current_house() else {
            return true;
        };
        let left = command_sender(&self.session, &self.houses, owner)
            .is_some_and(|player| self.session.player_signs().get(&player) == Some(&None));
        left || self
            .houses
            .get(&owner)
            .is_none_or(|house| house.is_defeated())
    }

    /// Whether the computer plays the base of the player at this machine.
    pub fn computer_plays_local_base(&self) -> bool {
        self.session
            .current_house()
            .and_then(|owner| self.houses.get(&owner))
            .is_some_and(|house| house.stand_in().is_some())
    }

    /// The match frames from one of a player's signs to the next.
    pub fn sign_frames(&self) -> u32 {
        SIGN_SECONDS * self.match_frames_per_second()
    }

    /// The players of `owner`'s House who are here: their games gave a sign
    /// within the last [`SILENT_SECONDS`].
    fn players_here(&self, owner: InternedId) -> impl Iterator<Item = i8> + '_ {
        let now = self.session.binary_frame();
        let patience = SILENT_SECONDS * self.match_frames_per_second();
        self.house_players(owner).filter(move |player| {
            let sign = self.session.player_signs().get(player).copied().flatten();
            sign.is_some_and(|heard| now.wrapping_sub(heard) <= patience)
        })
    }

    /// The game of `player`, who plays `owner`'s House, says that they are
    /// `here`, and that it has `reached` this frame of the match, or that they
    /// leave for now. They get their base back from the computer once their
    /// game has caught up. False when the match doesn't go by signs.
    pub(crate) fn hear_player(
        &mut self,
        owner: InternedId,
        player: i8,
        here: bool,
        reached: u32,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.goes_by_signs()
            || !self
                .houses
                .get(&owner)
                .is_some_and(HouseState::is_player_seat)
        {
            return false;
        }
        let now = self.session.binary_frame();
        // The first sign of all starts the wait for everyone, also for a
        // player whose game never came this far.
        if self.session.player_signs().is_empty() {
            self.session.start_player_signs(now);
        }
        if !here {
            self.session.note_player_sign(player, None);
            return true;
        }
        let behind = now.saturating_sub(reached);
        let caught_up = behind <= CAUGHT_UP_SECONDS * self.match_frames_per_second();
        let house = &self.houses[&owner];
        let back = caught_up && house.player_may_return();
        if back || house.is_human() {
            self.session.note_player_sign(player, Some(now));
        }
        if back && self.player_takes_house(owner, rules, effects) {
            self.tell_who_plays(owner, PlayedBy::Player);
        }
        true
    }

    /// The computer plays on for every House none of whose players is here
    /// ([`Self::players_here`]), after each frame's orders: also for the only
    /// player, and when nobody is there at all. One who left for good is not
    /// away: their base has gone to the computer already, or goes.
    pub(crate) fn play_on_for_absent_players(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.goes_by_signs() || self.session.player_signs().is_empty() {
            return;
        }
        let deserted: Vec<InternedId> = self
            .houses
            .in_order()
            .filter(|house| {
                house.is_human()
                    && !house.left_game()
                    && !house.is_defeated()
                    && self.players_here(house.name()).next().is_none()
            })
            .map(HouseState::name)
            .collect();
        for house in deserted {
            self.computer_plays_until_back(house, rules, effects);
        }
    }

    /// The computer plays `owner`'s base until its player is back. A beaten
    /// player and an observer have none.
    fn computer_plays_until_back(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.session.is_observer_house(owner)
            && self.computer_takes_house(owner, LEAVERS_LEVEL, false, rules, effects)
        {
            self.tell_who_plays(owner, PlayedBy::ComputerUntilBack);
        }
    }

    /// Whether the computer would play `owner`'s base on if its player left
    /// now, as it may do already while they were away: the match has VERA's
    /// Computer Takeover on, and a teammate who has not been beaten still
    /// plays.
    pub fn computer_would_take_over(&self, owner: InternedId) -> bool {
        self.session.computer_takeover()
            && !self.session.is_observer_house(owner)
            && self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_player_seat() && !house.is_defeated())
            && self.has_present_teammate(owner, |teammate| !teammate.is_defeated())
    }

    /// Lets go of every base the computer plays for a player who left, once
    /// nobody of their team is in the match any more, not even watching: the
    /// other side has beaten everyone it played against.
    pub(crate) fn end_abandoned_stand_ins(&mut self) {
        let abandoned: Vec<InternedId> = self
            .houses
            .in_order()
            .filter(|house| {
                !house.is_defeated() && house.stand_in().is_some_and(StandIn::player_left)
            })
            .map(|house| house.name())
            .filter(|&owner| !self.has_present_teammate(owner, |_| true))
            .collect();
        for owner in abandoned {
            self.flag_house_to_die(owner);
        }
    }

    /// Whether a person still in the match, whose House `admits`, is allied
    /// with `owner` both ways.
    fn has_present_teammate(
        &self,
        owner: InternedId,
        admits: impl Fn(&HouseState) -> bool,
    ) -> bool {
        let allied = |from, to| self.house_alliances.is_allied(&self.interner, from, to);
        self.houses.in_order().any(|other| {
            other.name() != owner
                && other.player_present()
                && !self.session.is_observer_house(other.name())
                && admits(other)
                && allied(owner, other.name())
                && allied(other.name(), owner)
        })
    }

    /// The computer plays `owner`'s House from now on, at `level`, and
    /// remembers whose it is. `player_left` tells a player who is gone from
    /// one who handed it over. False when no person plays the House, or it is
    /// beaten.
    pub(crate) fn computer_takes_house(
        &mut self,
        owner: InternedId,
        level: AiDifficulty,
        player_left: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let policy = self.session.rule_policy();
        let frame = self.session.binary_frame() as i32;
        let recorded = self.playing_computer_inputs();
        let Some(index) = self.houses.index_of(owner) else {
            return false;
        };
        let index = index as i32;
        let house = self.houses.get_mut(&owner).expect("indexed House");
        if !house.is_human() || house.is_defeated() || house.is_to_die() {
            return false;
        }
        let country = house
            .country()
            .map(|country| self.interner.resolve(country));
        let biases = rules.country_difficulty_biases(country.unwrap_or_default());
        house.seat_stand_in(player_left);
        // The launch's order for a computer player's slot.
        house.set_difficulty(
            HouseDifficulty::from_native(level.as_i32()).expect("AI level"),
            &rules.general,
            biases,
            policy,
            index,
            frame,
        );
        let profile = match level {
            AiDifficulty::Vera => AiProfile::Adaptive,
            AiDifficulty::Easy | AiDifficulty::Normal | AiDifficulty::Hard => AiProfile::Original,
        };
        house.play_ai_profile(profile, rules, index, frame);
        if house.commander_uses_player_rules(policy) {
            house.set_difficulty_multipliers(
                HouseDifficulty::Normal,
                &rules.general,
                biases,
                policy,
            );
        }
        house.stamp_computer_iq(rules.general.max_iq_levels);
        if recorded && house.plays_commander() {
            // The recording holds what this commander decided.
            house.start_recorded_commander(false, true);
        }
        crate::sim::production::abandon_house_factories(self, rules, owner, effects);
        self.end_planned_paths(owner);
        self.free_player_groups(owner);
        self.repair_standing_base(owner);
        if crate::sim::world::plan_standing_base(self, owner, rules) {
            self.adopt_standing_base(owner, rules);
            self.houses
                .get_mut(&owner)
                .expect("indexed House")
                .enable_ai_deploy_latches();
        }
        true
    }

    /// A person plays `owner`'s House again: the computer's teams break up,
    /// what it was building is refunded, and nothing of its plans stays. The
    /// House keeps everything it built and its units their last orders. False
    /// when no computer stands in there, or the House is beaten.
    pub(crate) fn player_takes_house(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.houses.get(&owner).is_some_and(|house| {
            house.stand_in().is_some() && !house.is_defeated() && !house.is_to_die()
        }) {
            return false;
        }
        let teams: Vec<u64> = self
            .team_script_vm
            .teams_in_order()
            .filter(|team| team.owner() == owner)
            .map(|team| team.id())
            .collect();
        for team in teams {
            self.destroy_team(team, rules);
            self.apply_call_follow_ups(rules, effects);
        }
        crate::sim::production::abandon_house_factories(self, rules, owner, effects);
        let policy = self.session.rule_policy();
        let frame = self.session.binary_frame() as i32;
        let index = self.houses.index_of(owner).expect("checked House") as i32;
        // Outside a network game this is the one player's own House.
        let played_here = self.session.current_house() == Some(owner);
        let house = self.houses.get_mut(&owner).expect("checked House");
        let country = house
            .country()
            .map(|country| self.interner.resolve(country));
        let biases = rules.country_difficulty_biases(country.unwrap_or_default());
        let difficulty = house.seat_player(played_here).expect("checked stand-in");
        house.set_difficulty(difficulty, &rules.general, biases, policy, index, frame);
        true
    }

    /// Units leave the paths their player planned: each leg is one more order
    /// of a player's, which a computer's House would not carry out.
    fn end_planned_paths(&mut self, owner: InternedId) {
        for path in self.planning_paths(owner) {
            self.planning_detach_actor(path.actor_id);
        }
    }

    /// The player's Ctrl groups move off the number the computer's teams look
    /// at, which would keep every grouped unit out of them. The keys go on
    /// reading them. A network game keeps them there from the start.
    fn free_player_groups(&mut self, owner: InternedId) {
        if self.session.execution_topology().is_lockstep() {
            return;
        }
        let grouped: Vec<(u64, i32)> = self
            .substrate
            .entities
            .iter_sorted()
            .filter(|(_, entity)| entity.owner() == owner && entity.object_group() != -1)
            .map(|(id, entity)| (id, entity.object_group()))
            .collect();
        for (id, group) in grouped {
            let entity = self.substrate.entities.get_mut(id).expect("listed entity");
            entity.assign_object_group(-1);
            entity.assign_local_control_group(group);
        }
    }

    /// The computer repairs `owner`'s standing buildings from now on, as it
    /// does those it puts up itself.
    fn repair_standing_base(&mut self, owner: InternedId) {
        let buildings = self.houses[&owner].base_projection().buildings().to_vec();
        for id in buildings {
            if let Some(building) = self.substrate.entities.get_mut(id) {
                building.seldom.ai_sell_repair.make_repairable();
            }
        }
    }

    /// Counts what stands in `owner`'s base as built in its new plan: each
    /// building, and each installed upgrade, fills the first entry of its type
    /// that is still open, and the defenses the open places left for one. The
    /// entries left are what the computer builds next.
    pub(crate) fn adopt_standing_base(&mut self, owner: InternedId, rules: &RuleSet) {
        let mut standing = self.standing_base(owner, rules);
        let plan = self
            .houses
            .get_mut(&owner)
            .expect("planned House")
            .base_plan_mut();
        // The first entry is the yard the plan was made around, which may be
        // another side's.
        let centre = plan.nodes().first().map(|node| node.packed_cell);
        if let Some(yard) = standing.iter().position(|built| Some(built.cell) == centre) {
            plan.remove(0);
            plan.insert(0, standing.remove(yard).entry());
        }
        for index in 1..plan.nodes().len() {
            let wanted = plan.nodes()[index].type_or_control;
            if let Some(found) = standing.iter().position(|built| built.kind == wanted) {
                plan.assign_site(index, standing.remove(found).cell);
                plan.mark_placed(index);
            }
        }
        let mut next = 0;
        for built in standing.iter().filter(|built| built.defense) {
            let Some(index) =
                (next..plan.nodes().len()).find(|&index| plan.nodes()[index].type_or_control == -1)
            else {
                break;
            };
            plan.place_defense(index, built.kind, built.cell);
            plan.mark_placed(index);
            next = index + 1;
            if let Some(kind) = built.mounted {
                let mounted = Standing { kind, ..*built };
                plan.insert_after(index, mounted.entry());
                next += 1;
            }
        }
    }

    /// `owner`'s buildings on the map in the order it got them, each followed
    /// by its upgrades.
    fn standing_base(&self, owner: InternedId, rules: &RuleSet) -> Vec<Standing> {
        let house = &self.houses[&owner];
        let country = house
            .country()
            .map(|country| CountryBuildMasks::for_country(rules, self.interner.resolve(country)));
        let wall_tower = rules
            .general
            .building_types
            .wall_tower
            .as_deref()
            .and_then(|id| rules.building_type_index(id));
        let mut standing = Vec::new();
        for &id in house.base_projection().buildings() {
            let Some((building, status)) = self.substrate.entities.get_with_status(id) else {
                continue;
            };
            let facts = &building.seldom.type_facts;
            let kind = facts.base_plan_type_index();
            if status.in_limbo() || kind < 0 {
                continue;
            }
            let cell = pack_base_plan_cell(
                i32::from(building.position.rx()),
                i32::from(building.position.ry()),
            );
            let upgrades: Vec<i32> = building
                .building_upgrades()
                .types()
                .iter()
                .flatten()
                .filter_map(|&upgrade| rules.building_type_index(self.interner.resolve(upgrade)))
                .collect();
            let mounted = (wall_tower == Some(kind))
                .then(|| upgrades.last().copied())
                .flatten();
            // A captured defense its country can't build stays unplanned.
            let defense = (facts.base_plan_is_defense() || mounted.is_some())
                && country.is_some_and(|country| {
                    rules.building_type_at(kind).is_some_and(|ty| {
                        candidate_allowed(
                            ty,
                            country,
                            house.side_index(),
                            self.session.game_options().super_weapons,
                            rules,
                        )
                    })
                });
            standing.push(Standing {
                kind,
                cell,
                defense,
                mounted,
            });
            if mounted.is_none() {
                standing.extend(upgrades.into_iter().map(|kind| Standing {
                    kind,
                    cell,
                    defense: false,
                    mounted: None,
                }));
            }
        }
        standing
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "stand_in_tests.rs"]
mod tests;
