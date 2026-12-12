//! Authored campaign room choices and validation invariants (`Layer::Match`).

use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::app::match_runtime::session::MatchSession;
use crate::map::campaign_manifest::CampaignStage;
use crate::map::source::{is_logical_name, valid_source_sha256};
use crate::sim::campaign_carry_over::StageCarryOver;
use crate::sim::scenario_bootstrap::AuthoredCampaignStart;
use crate::skirmish_launch::{NETWORK_PLAYER_SLOT_COUNT, SkirmishHumanSlot};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignRoom {
    series: String,
    stage: String,
    manifest_sha256: String,
    map_sha256: String,
    effective_map_digest: String,
    pub attempt: u32,
    player_limit: u8,
    difficulty: i32,
    playing_sources: Vec<PlayingSource>,
    carry_over: StageCarryOver,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayingSource {
    pub player: String,
    pub role: String,
}

pub fn stage_player_limit(stage: &CampaignStage) -> u8 {
    let seats = if stage.roles.is_empty() {
        // A stage can opt into sharing the map's player House with just a
        // player count. Keep a plain single-player stage at one seat.
        usize::from(stage.max_players.or(stage.min_players).unwrap_or(1))
    } else {
        stage
            .roles
            .len()
            .min(usize::from(stage.max_players.unwrap_or(u8::MAX)))
    };
    seats.min(NETWORK_PLAYER_SLOT_COUNT) as u8
}

impl CampaignRoom {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        series: String,
        stage: String,
        manifest_sha256: String,
        map_sha256: String,
        effective_map_digest: String,
        attempt: u32,
        player_limit: u8,
        difficulty: i32,
        playing_sources: Vec<PlayingSource>,
        carry_over: StageCarryOver,
    ) -> Self {
        Self {
            series,
            stage,
            manifest_sha256,
            map_sha256,
            effective_map_digest,
            attempt,
            player_limit,
            difficulty,
            playing_sources,
            carry_over,
        }
    }

    pub fn series(&self) -> &str {
        &self.series
    }

    pub fn stage(&self) -> &str {
        &self.stage
    }

    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    pub fn map_sha256(&self) -> &str {
        &self.map_sha256
    }

    pub fn effective_map_digest(&self) -> &str {
        &self.effective_map_digest
    }

    pub fn online_agreement(&self) -> (&str, &str) {
        (&self.map_sha256, &self.effective_map_digest)
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn set_difficulty(&mut self, difficulty: i32) -> bool {
        if self.difficulty == difficulty {
            return false;
        }
        self.difficulty = difficulty;
        true
    }

    pub fn playing_sources(&self) -> &[PlayingSource] {
        &self.playing_sources
    }

    pub fn carry_over(&self) -> &StageCarryOver {
        &self.carry_over
    }

    pub fn player_names(&self) -> impl Iterator<Item = &str> {
        self.playing_sources.iter().map(|seat| seat.player.as_str())
    }

    pub fn player_limit(&self) -> u8 {
        self.player_limit
    }

    pub fn source(&self, player: &str) -> Option<i8> {
        self.playing_sources
            .iter()
            .position(|seat| seat.player.eq_ignore_ascii_case(player))
            .and_then(|index| i8::try_from(index).ok())
    }

    pub fn player(&self, source: i8) -> Option<&str> {
        self.playing_sources
            .get(usize::try_from(source).ok()?)
            .map(|seat| seat.player.as_str())
    }

    pub fn assign_role(&mut self, prior: usize, role_name: &str) {
        if let Some(existing) = self
            .playing_sources
            .iter()
            .position(|seat| seat.role.eq_ignore_ascii_case(role_name))
        {
            let previous = self.playing_sources[prior].role.clone();
            self.playing_sources[existing].role = previous;
        }
        self.playing_sources[prior].role = role_name.to_owned();
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            is_logical_name(&self.series)
                && is_logical_name(&self.stage)
                && valid_source_sha256(&self.manifest_sha256)
                && valid_source_sha256(&self.map_sha256)
                && valid_source_sha256(&self.effective_map_digest)
                && (0..=2).contains(&self.difficulty)
                && self.attempt != 0
                && (1..=NETWORK_PLAYER_SLOT_COUNT as u8).contains(&self.player_limit),
            "invalid campaign room identity"
        );
        ensure!(
            !self.playing_sources.is_empty()
                && self.playing_sources.len() <= NETWORK_PLAYER_SLOT_COUNT
                && self
                    .playing_sources
                    .iter()
                    .all(|seat| !seat.player.is_empty())
                && self.playing_sources.windows(2).all(|pair| {
                    pair[0].player.to_ascii_lowercase() < pair[1].player.to_ascii_lowercase()
                }),
            "invalid or noncanonical campaign source roster"
        );
        self.carry_over.validate()?;
        Ok(())
    }

    pub fn with_roster<'a>(
        mut self,
        humans: impl Iterator<Item = &'a SkirmishHumanSlot>,
        stage: &CampaignStage,
    ) -> Self {
        let mut names = humans
            .filter(|human| !human.is_observer())
            .map(|human| human.name.clone())
            .collect::<Vec<_>>();
        names.sort_by_cached_key(|name| name.to_ascii_lowercase());
        let previous = std::mem::take(&mut self.playing_sources);
        let mut assigned = BTreeSet::new();
        self.playing_sources = names
            .into_iter()
            .map(|player| {
                let role = previous
                    .iter()
                    .find(|seat| seat.player.eq_ignore_ascii_case(&player))
                    .and_then(|seat| {
                        stage
                            .roles
                            .iter()
                            .find(|role| role.name.eq_ignore_ascii_case(&seat.role))
                    })
                    .filter(|role| assigned.insert(role.name.to_ascii_lowercase()))
                    .map_or_else(String::new, |role| role.name.clone());
                PlayingSource { player, role }
            })
            .collect();
        for seat in &mut self.playing_sources {
            if seat.role.is_empty()
                && let Some(role) = stage
                    .roles
                    .iter()
                    .find(|role| assigned.insert(role.name.to_ascii_lowercase()))
            {
                seat.role.clone_from(&role.name);
            }
        }
        self
    }

    pub fn validate_stage_count(&self, stage: &CampaignStage) -> Result<()> {
        ensure!(
            (usize::from(stage.min_players.unwrap_or(1))..=usize::from(stage_player_limit(stage)))
                .contains(&self.playing_sources.len()),
            "campaign playing roster does not meet stage bounds"
        );
        Ok(())
    }

    pub fn compile<'a>(
        &self,
        mut humans: impl Iterator<Item = &'a SkirmishHumanSlot>,
        stage: &CampaignStage,
        stage_index: usize,
    ) -> Result<AuthoredCampaignStart> {
        self.validate()?;
        self.validate_stage_count(stage)?;
        let count = self.playing_sources.len();
        let mut admitted = BTreeSet::new();
        ensure!(
            humans.all(|human| {
                !human.is_observer()
                    && self
                        .source(&human.name)
                        .is_some_and(|source| admitted.insert(source))
            }) && admitted.len() == count,
            "campaign playing roster does not match admitted participants"
        );
        let mut stage = stage.clone();
        if stage.roles.is_empty() {
            ensure!(
                self.playing_sources.iter().all(|seat| seat.role.is_empty()),
                "a campaign stage without roles cannot assign a role"
            );
        } else {
            let mut assigned = BTreeSet::new();
            stage.roles = self
                .playing_sources
                .iter()
                .map(|seat| {
                    stage
                        .roles
                        .iter()
                        .find(|role| role.name.eq_ignore_ascii_case(&seat.role))
                        .filter(|role| assigned.insert(role.name.to_ascii_lowercase()))
                        .cloned()
                        .with_context(|| format!("unavailable campaign role for {}", seat.player))
                })
                .collect::<Result<Vec<_>>>()?;
            stage
                .grants
                .retain(|grant| assigned.contains(&grant.role.to_ascii_lowercase()));
        }
        AuthoredCampaignStart::for_players(
            &stage,
            stage_index,
            self.difficulty,
            self.carry_over.clone(),
            count,
        )
    }
}

pub fn local_map_verified(session: &MatchSession) -> Option<bool> {
    session.campaign_room()?;
    Some(
        session
            .network_setup()
            .is_some_and(|setup| session.network_map_status(setup.local_player_index) == Some(1)),
    )
}
