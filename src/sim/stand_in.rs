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
//! [`HouseState::is_player_seat`]: crate::sim::house_state::HouseState::is_player_seat

use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell};
use crate::sim::command::{self, Command, HouseController};
use crate::sim::house_state::{HouseDifficulty, HouseState, HouseUiName};
use crate::sim::intern::InternedId;
use crate::sim::world::{FrameEffects, LifecycleOutput, Simulation};
pub use crate::skirmish_launch::AiDifficulty;

/// The computer that plays a leaver's base on for their team: VERA AI, which
/// plays by a player's own prices and rules, so the team neither gains nor
/// loses by the change. The extra ore it gets as an opponent, it doesn't get
/// here (`effective_purifier_count`).
const LEAVERS_LEVEL: AiDifficulty = AiDifficulty::Vera;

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
/// decides: the game's speed and options, leaving, and playing it again.
pub(crate) const fn player_still_sends(opcode: u8) -> bool {
    matches!(
        opcode,
        command::OPTIONS_OPCODE
            | command::GAME_SPEED_OPCODE
            | command::EXIT_OPCODE
            | command::DESTRUCT_OPCODE
            | command::VERA_HAND_OVER_OPCODE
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
        | Command::HandOver { .. } => true,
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
    /// Not in a network game yet, where only a leaver's base changes hands.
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
            self.lifecycle_outputs
                .emit(LifecycleOutput::HouseHandedOver {
                    owner: house,
                    computer: controller != HouseController::Player,
                });
        }
        handed_over
    }

    /// `owner`'s player left the match, or lost their connection for good:
    /// with VERA's Computer Takeover on, the computer plays their base on for
    /// a teammate who still plays. False when the base should go instead.
    pub(crate) fn computer_takes_over_from_leaver(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let taken_over = self.computer_would_take_over(owner)
            && self.computer_takes_house(owner, LEAVERS_LEVEL, true, rules, effects);
        if taken_over {
            self.lifecycle_outputs
                .emit(LifecycleOutput::HouseHandedOver {
                    owner,
                    computer: true,
                });
        }
        taken_over
    }

    /// Whether the computer would play `owner`'s base on if its player left
    /// now: the match has VERA's Computer Takeover on, and a teammate who has
    /// not been beaten still plays.
    pub fn computer_would_take_over(&self, owner: InternedId) -> bool {
        self.session.computer_takeover()
            && !self.session.is_observer_house(owner)
            && self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_human() && !house.is_defeated())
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
