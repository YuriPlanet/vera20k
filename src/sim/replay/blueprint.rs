//! Authored frame-zero launch inputs. Live transport and shell settings never
//! cross this boundary. The admitted session owns rules and source authority.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::ReplayStartOptions;
use crate::rules::personal_rules::PersonalRules;
use crate::rules::rule_policy::BootstrapRuleProfile;
use crate::sim::campaign_carry_over::CampaignCarryOver;
use crate::sim::game_options::GameOptions;
use crate::sim::scenario_bootstrap::{
    AuthoredCampaignStart, MatchLaunchDescriptor, MatchNetworkStart,
};
use crate::sim::scenario_session::ScenarioSession;
use crate::skirmish_launch::{
    BotSeat, PreFillHouseRoster, SKIRMISH_MAX_SLOT_COUNT, SkirmishAiSlot, SkirmishHumanSlot,
    SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLaunchSession,
};
use crate::skirmish_modes::MpModeClass;

/// Versioned by its containing `ReplayStartup`. The admitted session stays
/// outside the tagged payload so JSON decodes its integer-keyed maps directly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchStartBlueprint {
    admitted: ScenarioSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) continuation_locals: Option<crate::sim::trigger_runtime::RetainedLocalVariables>,
    #[serde(flatten)]
    launch: ReplayLaunch,
}

/// Campaign identifies an authored scripted lockstep match with campaign rules.
/// The `generated` tag is reserved for an accepted random-map startup.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplayLaunch {
    Skirmish(AuthoredMatchStart),
    Cooperative(AuthoredMatchStart),
    Campaign(CampaignReplayStart),
}

/// Old scripted slot launches retain their original Campaign payload.
/// Authored House launches carry the role roster that built their world.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CampaignReplayStart {
    MapHouses(MapHouseReplayStart),
    Slots(AuthoredMatchStart),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapHouseReplayStart {
    map_houses: AuthoredCampaignStart,
}

#[derive(Clone, Copy)]
pub enum ReplayLaunchInput<'a> {
    Slots(&'a SkirmishLaunchSession),
    MapHouses(&'a AuthoredCampaignStart),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredMatchStart {
    mode: MatchMode,
    humans: Vec<SkirmishHumanSlot>,
    local_player_index: usize,
    opponents: Vec<SkirmishAiSlot>,
    /// Record every Westwood seat so older games without its marker
    /// can still restore their VERA team AI.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    original_ai_slots: Vec<u8>,
    constructor_roster: PreFillHouseRoster,
    options: GameOptions,
    teams: Option<u8>,
    /// The seats' own starting credits (`SkirmishLaunchOptions::seat_credits`).
    /// Left out while empty, so a replay without them reads as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    seat_credits: Vec<crate::skirmish_launch::SeatCredits>,
    quick_coop_starts: bool,
    personal_rules: PersonalRules,
    #[serde(skip_serializing_if = "Option::is_none")]
    campaign_carry_over: Option<CampaignCarryOver>,
    /// The bot seats (RFC 0001 6j): playback reads each file from the Bots
    /// folder and checks its digest, as the launch did. Left out while
    /// empty, so a replay without bots reads as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bot_seats: Vec<BotSeat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchMode {
    class: MpModeClass,
    id: i32,
    override_file: String,
    allies_allowed: bool,
    must_ally: bool,
}

impl MatchStartBlueprint {
    pub fn capture(
        launch: ReplayLaunchInput<'_>,
        admitted: &ScenarioSession,
        options: ReplayStartOptions,
    ) -> Result<Self> {
        let launch = match launch {
            ReplayLaunchInput::Slots(launch) => launch,
            ReplayLaunchInput::MapHouses(start) => {
                anyhow::ensure!(
                    !options.quick_coop_starts
                        && options.campaign_carry_over.is_none()
                        && options.continuation_locals.is_none()
                        && !options.personal_rules.in_effect(),
                    "MapHouses playback does not use stock slot launch options"
                );
                let blueprint = Self {
                    admitted: admitted.clone().with_replay_view(None),
                    continuation_locals: None,
                    launch: ReplayLaunch::Campaign(CampaignReplayStart::MapHouses(
                        MapHouseReplayStart {
                            map_houses: start.clone(),
                        },
                    )),
                };
                blueprint.validate()?;
                return Ok(blueprint);
            }
        };
        let mode = &launch.mode;
        let facts = AuthoredMatchStart {
            mode: MatchMode {
                class: mode.class,
                id: mode.id,
                override_file: mode.override_file.clone(),
                allies_allowed: mode.allies_allowed,
                must_ally: mode.must_ally,
            },
            humans: launch.humans.clone(),
            local_player_index: launch.local_player_index,
            opponents: launch.opponents.clone(),
            original_ai_slots: launch
                .opponents
                .iter()
                .filter(|seat| {
                    launch.computer_profile(seat) == crate::rules::vera_ai::AiProfile::Original
                })
                .map(|seat| seat.raw_slot_index)
                .collect(),
            constructor_roster: launch.pre_fill_house_roster().into_owned(),
            options: launch.options.to_game_options(launch.ai_player_count),
            teams: launch.options.teams,
            seat_credits: launch.options.seat_credits.clone(),
            quick_coop_starts: options.quick_coop_starts,
            personal_rules: options.personal_rules,
            campaign_carry_over: options.campaign_carry_over,
            bot_seats: launch.bot_seats().to_vec(),
        };
        let launch = if scripted_lockstep(admitted) {
            ReplayLaunch::Campaign(CampaignReplayStart::Slots(facts))
        } else if mode.class == MpModeClass::Cooperative {
            ReplayLaunch::Cooperative(facts)
        } else {
            ReplayLaunch::Skirmish(facts)
        };
        let blueprint = Self {
            admitted: admitted.clone(),
            continuation_locals: options.continuation_locals,
            launch,
        };
        blueprint.validate()?;
        Ok(blueprint)
    }

    fn slot_facts(&self) -> Option<&AuthoredMatchStart> {
        match self.launch() {
            ReplayLaunch::Skirmish(facts)
            | ReplayLaunch::Cooperative(facts)
            | ReplayLaunch::Campaign(CampaignReplayStart::Slots(facts)) => Some(facts),
            ReplayLaunch::Campaign(CampaignReplayStart::MapHouses(_)) => None,
        }
    }

    pub fn map_houses(&self) -> Option<&AuthoredCampaignStart> {
        match self.launch() {
            ReplayLaunch::Campaign(CampaignReplayStart::MapHouses(start)) => {
                Some(&start.map_houses)
            }
            ReplayLaunch::Skirmish(_)
            | ReplayLaunch::Cooperative(_)
            | ReplayLaunch::Campaign(CampaignReplayStart::Slots(_)) => None,
        }
    }

    pub fn launch(&self) -> &ReplayLaunch {
        &self.launch
    }

    pub fn admitted(&self) -> &ScenarioSession {
        &self.admitted
    }

    pub(super) fn campaign_carry_over(&self) -> Option<&CampaignCarryOver> {
        self.slot_facts()?.campaign_carry_over.as_ref()
    }

    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.continuation_locals.is_none()
                || (self.campaign_carry_over().is_some()
                    && matches!(self.launch(), ReplayLaunch::Cooperative(_))),
            "local variables require a continuing co-op match"
        );
        if let Some(start) = self.map_houses() {
            start.validate()?;
            anyhow::ensure!(
                self.admitted.execution_topology().is_lockstep()
                    && self.admitted.multiplayer_mode_class().is_none()
                    && self.admitted.campaign_mission_counter() == Some(start.mission_counter())
                    && self.admitted.rule_policy() == start.rule_policy(),
                "MapHouses replay disagrees with admitted campaign startup"
            );
            return Ok(());
        }
        let facts = self
            .slot_facts()
            .context("replay launch has no slot startup")?;
        let scripted = scripted_lockstep(&self.admitted);
        anyhow::ensure!(facts.personal_rules.match_cheat().is_none()
            || self.admitted.game_mode()==crate::sim::scenario_session::ScenarioGameMode::Skirmish,
            "match cheat profile in non-Skirmish replay");
        anyhow::ensure!(
            match self.launch() {
                ReplayLaunch::Skirmish(_) =>
                    facts.mode.class != MpModeClass::Cooperative && !scripted,
                ReplayLaunch::Cooperative(_) =>
                    facts.mode.class == MpModeClass::Cooperative && !scripted,
                ReplayLaunch::Campaign(CampaignReplayStart::Slots(_)) => scripted,
                ReplayLaunch::Campaign(CampaignReplayStart::MapHouses(_)) => false,
            } && self.admitted.multiplayer_mode_class() == Some(facts.mode.class),
            "replay launch kind disagrees with its admitted mode"
        );
        anyhow::ensure!(
            facts.campaign_carry_over.is_none()
                || matches!(
                    self.launch(),
                    ReplayLaunch::Cooperative(_) | ReplayLaunch::Campaign(_)
                ) && self.admitted.execution_topology().is_lockstep(),
            "only a Cooperative or scripted lockstep replay can inherit a campaign record"
        );
        anyhow::ensure!(
            facts.local_player_index < facts.humans.len()
                && facts.humans.len() + facts.opponents.len() <= SKIRMISH_MAX_SLOT_COUNT
                && facts.options.ai_players >= 0
                && facts.options.ai_players as usize <= SKIRMISH_MAX_SLOT_COUNT,
            "invalid replay launch seats"
        );
        anyhow::ensure!(
            !facts
                .humans
                .iter()
                .any(|human| human.slot.country_random || human.slot.color_random)
                && !facts.opponents.iter().any(|opponent| {
                    opponent.country_random
                        || opponent.color_random
                        || usize::from(opponent.raw_slot_index) >= SKIRMISH_MAX_SLOT_COUNT
                })
                && facts
                    .opponents
                    .windows(2)
                    .all(|pair| { pair[0].raw_slot_index < pair[1].raw_slot_index }),
            "invalid replay launch choices"
        );
        Ok(())
    }

    pub(in crate::sim::replay) fn launch_descriptor(
        &self,
        map_file: &str,
        vera_commander_slots: &[u8],
    ) -> Result<MatchLaunchDescriptor> {
        self.launch_for_playback(map_file, vera_commander_slots, false)
    }

    pub(super) fn recorded_seats(&self) -> &[BotSeat] {
        self.slot_facts().map_or(&[], |s| s.bot_seats.as_slice())
    }

    /// House names use the opponent's ordinal. Controller bindings use
    /// raw lobby slots, which can include observers and empty slots.
    pub(super) fn controller_names(&self, commanders: &[u8]) -> Vec<(String, String)> {
        let Some(facts) = self.slot_facts() else {
            return Vec::new();
        };
        facts
            .opponents
            .iter()
            .enumerate()
            .map(|(i, ai)| {
                let slot = ai.raw_slot_index;
                let label = if let Some(bot) = facts
                    .bot_seats
                    .iter()
                    .find(|bot| bot.raw_slot_index == slot)
                {
                    let stem = bot
                        .file
                        .rsplit_once('.')
                        .map_or(bot.file.as_str(), |(stem, _)| stem);
                    let stem = stem
                        .rsplit_once('-')
                        .filter(|(name, suffix)| {
                            !name.is_empty() && suffix.len() >= 8 && bot.sha256.starts_with(suffix)
                        })
                        .map_or(stem, |(name, _)| name);
                    let short: String = stem
                        .chars()
                        .filter(|&c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '))
                        .take(18)
                        .collect();
                    if short.trim().is_empty() {
                        "Bot".into()
                    } else {
                        short
                    }
                } else if commanders.contains(&slot) {
                    "VERA AI".into()
                } else if facts.original_ai_slots.contains(&slot) {
                    "Original AI".into()
                } else {
                    "Computer".into()
                };
                (crate::skirmish_launch::computer_house_name(i), label)
            })
            .collect()
    }

    pub(super) fn launch_for_playback(
        &self,
        map_file: &str,
        vera_commander_slots: &[u8],
        recorded: bool,
    ) -> Result<MatchLaunchDescriptor> {
        self.validate()?;
        let facts = self
            .slot_facts()
            .context("replay uses the authored House roster rather than player slots")?;
        let mode = SkirmishLaunchMode {
            class: facts.mode.class,
            id: facts.mode.id,
            override_file: facts.mode.override_file.clone(),
            allies_allowed: facts.mode.allies_allowed,
            must_ally: facts.mode.must_ally,
            ui_name_key: String::new(),
            tooltip_key: String::new(),
            map_filter: String::new(),
            random_maps_allowed: false,
        };
        let mut options = SkirmishLaunchOptions::from_game_options(&facts.options);
        options.teams = facts.teams;
        options
            .set_seat_credits(facts.seat_credits.clone())
            .map_err(|error| anyhow::anyhow!(error))?;
        let mut session = SkirmishLaunchSession::from_rows(
            mode,
            Some(map_file.to_owned()),
            facts.humans.clone(),
            facts.local_player_index,
            facts.opponents.clone(),
            options,
        );
        session.ai_player_count = facts.options.ai_players;
        // Older Easy and Medium seats lack an Original AI marker. A Medium
        // seat could even have a commander after the multiplayer bonus.
        for seat in &session.opponents {
            let slot = seat.raw_slot_index;
            if facts.original_ai_slots.contains(&slot) {
                session.original_ai_slots.push(slot);
            } else if !vera_commander_slots.contains(&slot) {
                session.previous_vera_slots.push(slot);
            } else if seat.difficulty != crate::skirmish_launch::AiDifficulty::Vera {
                session.legacy_commander_slots.push(slot);
            }
        }
        session.retain_recorded_house_roster(facts.constructor_roster.clone());
        session
            .set_bot_seats(facts.bot_seats.clone())
            .map_err(anyhow::Error::msg)
            .context("invalid replay bot seats")?;
        if recorded {
            anyhow::ensure!(
                !session.bot_seats().is_empty(),
                "no bot seats in input replay"
            );
            session.retain_replay_bot_inputs();
        }
        let mut launch = MatchLaunchDescriptor::from_resolved(session)
            .map_err(anyhow::Error::msg)
            .context("invalid replay launch")?
            .with_continuation_locals(self.continuation_locals.clone())
            .with_rule_policy(self.admitted.rule_policy())
            .with_control_grants(self.admitted.control_grants().to_vec());
        if facts.quick_coop_starts {
            launch = launch.with_quick_coop_starts();
        }
        launch.set_personal_rules(facts.personal_rules.clone());
        launch.validate_match_cheat(self.admitted.game_mode()).map_err(anyhow::Error::msg)?;
        if self.admitted.execution_topology().is_lockstep() {
            launch.set_network_start(MatchNetworkStart {
                max_ahead_frames: self.admitted.network_max_ahead_frames(),
                tournament: self.admitted.wol_tournament(),
                squad_lists: self.admitted.wol_squad_lists().clone(),
            });
        }
        Ok(launch)
    }
}

fn scripted_lockstep(admitted: &ScenarioSession) -> bool {
    admitted.execution_topology().is_lockstep()
        && admitted.rule_policy().bootstrap() == BootstrapRuleProfile::Campaign
}
