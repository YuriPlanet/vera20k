//! State that `scenario_session` owns.

use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
use std::hash::Hash;

/// The scenario's execution semantics. Replaying a LAN/WOL game preserves
/// its lockstep semantics without requiring live transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ExecutionTopology {
    LocalOffline,
    LockstepNetwork,
}

impl ExecutionTopology {
    pub const fn is_lockstep(self) -> bool {
        matches!(self, Self::LockstepNetwork)
    }

    /// Queue_AI at 0x00647260 uses the multiplayer body for lockstep.
    pub const fn command_queue_route(self) -> crate::sim::world::world_state::CommandQueueRoute {
        match self {
            Self::LockstepNetwork => crate::sim::world::world_state::CommandQueueRoute::Multiplayer,
            Self::LocalOffline => crate::sim::world::world_state::CommandQueueRoute::SinglePlayer,
        }
    }
}

/// SessionClass GameMode A8B238. The exact active mode survives startup and
/// save/restore; zero/nonzero tests are projections of this single value.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum ScenarioGameMode {
    #[default]
    Campaign,
    Lan,
    Wol,
    Skirmish,
    Other,
}

impl ScenarioGameMode {
    pub const fn from_game_mode(raw: i32) -> Self {
        match raw {
            0 => Self::Campaign,
            3 => Self::Lan,
            4 => Self::Wol,
            5 => Self::Skirmish,
            _ => Self::Other,
        }
    }
    /// Compatibility input for callers that only described offline sessions.
    pub const fn from_legacy_nonzero(nonzero: bool) -> Self {
        if nonzero {
            Self::Skirmish
        } else {
            Self::Campaign
        }
    }
    /// `g_GameMode` 0 or 5: campaign or skirmish.
    pub const fn is_single_player(self) -> bool {
        matches!(self, Self::Campaign | Self::Skirmish)
    }
    pub const fn is_network(self) -> bool {
        self.execution_topology().is_lockstep()
    }
    pub const fn execution_topology(self) -> ExecutionTopology {
        match self {
            Self::Lan | Self::Wol => ExecutionTopology::LockstepNetwork,
            Self::Campaign | Self::Skirmish | Self::Other => ExecutionTopology::LocalOffline,
        }
    }
    pub const fn stock_rule_policy(
        self,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        self.stock_rule_policy_for_bootstrap(self.bootstrap_rule_profile(), class)
    }
    pub const fn stock_rule_policy_for_bootstrap(
        self,
        profile: BootstrapRuleProfile,
        class: Option<crate::skirmish_modes::MpModeClass>,
    ) -> RulePolicy {
        let lockstep = self.execution_topology().is_lockstep();
        let rules = match profile {
            BootstrapRuleProfile::Campaign => RulePolicy::stock_campaign(),
            BootstrapRuleProfile::Multiplayer => RulePolicy::stock_multiplayer(),
        }
        .with_allows_ownerless_terrain_logic(self.is_single_player());
        // A recorded multiplayer execution mode can rebuild a campaign map.
        // Campaign construction never uses the multiplayer mode object's rules.
        if matches!(profile, BootstrapRuleProfile::Campaign) {
            return rules.with_counts_player_control_as_human(!lockstep);
        }
        match class {
            Some(class) => {
                let policy = class.policy();
                rules
                    .with_mod_map_additions(
                        rules.mod_map_additions() && policy.allows_mod_map_additions,
                    )
                    .with_shared_allied_victory(policy.shared_allied_victory)
                    .with_skips_network_score_dialog(policy.skips_network_score_dialog)
                    .with_paranoid_ignores_allies_allowed(policy.permits_all_allied)
                    .with_network_diplomacy_briefing(policy.restates_mission_for_diplomacy)
                    .with_starting_house_role_alliances(policy.allies_starting_houses_by_role)
                    .with_ares_psychic_reveal_exclusions(
                        rules.ares_psychic_reveal_exclusions() && !policy.permits_all_allied,
                    )
            }
            // A legacy network startup can lack an MPGameMode object.
            None if lockstep => rules.with_ares_psychic_reveal_exclusions(false),
            None => rules,
        }
    }
    pub const fn is_nonzero(self) -> bool {
        !matches!(self, Self::Campaign)
    }
    pub const fn bootstrap_rule_profile(self) -> BootstrapRuleProfile {
        match self {
            Self::Campaign => BootstrapRuleProfile::Campaign,
            Self::Lan | Self::Wol | Self::Skirmish | Self::Other => {
                BootstrapRuleProfile::Multiplayer
            }
        }
    }
    /// The stable wire spelling shared by every consumer that names a session's
    /// `GameMode` as text (dashboard telemetry).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Campaign => "campaign",
            Self::Lan => "lan",
            Self::Wol => "wol",
            Self::Skirmish => "skirmish",
            Self::Other => "other",
        }
    }
}
