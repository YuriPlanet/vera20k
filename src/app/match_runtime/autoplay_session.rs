//! One auto-play session: the host, and the presentation its orders owe the
//! player.
//!
//! Auto play is the player's other hand, and the rule is that the interface
//! must not be able to tell the two apart. A click writes more than a command:
//! a PRODUCE press sets the cameo's `request1` and its predicted clock, and a
//! refused order says so. Auto play therefore may not simply queue commands —
//! it must queue them *and* write the same presentation, and that pairing
//! belongs in one place.
//!
//! This is that place. It is the only code that steps the host, and it mirrors
//! every admitted command before handing it back to the frame. A command with a
//! visible half that is missing from [`cameo_mirror`] shows nothing, and
//! [`cameo_mirror`] is small enough to read in one sitting.

use std::collections::BTreeSet;

use crate::rules::ruleset::RuleSet;
use crate::sim::autoplay::AutoPlayHost;
use crate::sim::command::Command;
use crate::sim::control::board::AutoPlayDomains;
use crate::sim::intern::InternedId;
use crate::sim::world::{Simulation, TickLane};

use crate::app::sidebar_projection::SidebarProjectionState;
use super::sim_tick::FrameResume;

/// Only the first ordinary offline pass may introduce fresh policy input.
pub(super) fn runs_on_frame(
    lane: TickLane,
    resume: FrameResume,
    replaying: bool,
    live_network: bool,
) -> bool {
    lane == TickLane::Ordinary && resume == FrameResume::None && !replaying && !live_network
}

/// A host plus the presentation duty that comes with it.
pub(crate) struct AutoplaySession {
    host: AutoPlayHost,
}

impl AutoplaySession {
    pub(crate) fn new(host: AutoPlayHost) -> Self {
        Self { host }
    }

    /// Which halves of the work the session lets through now.
    pub(crate) fn domains(&self) -> AutoPlayDomains {
        self.host.domains()
    }

    pub(crate) fn set_domains(&mut self, domains: AutoPlayDomains) {
        self.host.set_domains(domains);
    }

    /// A paused session still tracks player authority, but ControlBoard
    /// cannot submit native commands when every requested domain is off.
    /// Use requested, not effective, work: a manual hold may expire this frame.
    pub(super) fn may_write_world(&self) -> bool {
        self.domains().any()
    }

    /// The brain driving the house, for the HUD line.
    pub(crate) fn policy_name(&self) -> &'static str {
        self.host.policy_name()
    }

    /// The house every command is stamped with.
    pub(crate) fn owner(&self) -> InternedId {
        self.host.owner()
    }

    /// The members of the player's numbered control groups, not the AI roster.
    pub(crate) fn take_back(&mut self, taken: BTreeSet<u64>) {
        self.host.take_back(taken);
    }

    pub(crate) fn toggle_manual_reservation(&mut self, sim: &Simulation, rules: &RuleSet,
        selected: &[u64]) -> Option<(bool, usize)> {
        self.host.toggle_manual_reservation(sim, rules, selected)
    }

    pub(crate) fn manual_counts(&self) -> (usize, usize) { self.host.manual_counts() }
    pub(crate) fn effective_work(&self) -> AutoPlayDomains { self.host.effective_work() }

    /// One frame of auto play: what the host asks for, mirrored into the strip.
    ///
    /// Returns the commands the gate admitted, in issue order, for the caller's
    /// diagnostics. The simulation is never written here; every answer leaves as
    /// a command through the same ingress a player's click uses.
    pub(crate) fn step(
        &mut self,
        sim: &mut Simulation,
        rules: &RuleSet,
        projection: &mut SidebarProjectionState,
    ) -> Vec<Command> {
        // Reject a changed authority before touching the session's leases.
        if !sim.session().game_mode().is_single_player()
            || sim.session().replay_observer()
            || sim.session().has_custom_control_grants()
            || sim.session().current_house() != Some(self.host.owner())
        {
            return Vec::new();
        }
        // A group assigned this frame is visible before brain.step.
        let player_groups: BTreeSet<u64> = sim
            .projected_control_groups()
            .into_iter()
            .flatten()
            .collect();
        self.host.take_back(player_groups);
        let issued = self.host.step_with_pending_input(sim, rules);
        let owner = self.host.owner();
        for command in &issued {
            projection.model.mirror_auto_play(sim, rules, owner, command);
        }
        issued
    }
}

#[cfg(all(test, tests_app_match_host))]
mod tests {
    use super::*;
    use crate::sim::autoplay::ScriptedPolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    #[test]
    fn autoplay_v4_only_new_offline_frames_issue() {
        for lane in [TickLane::Ordinary, TickLane::NetworkModal] {
            use super::super::sim_tick::InterruptedFrame;
            for resume in [
                FrameResume::None,
                FrameResume::NetworkWait,
                FrameResume::OutcomeWait,
                FrameResume::QueueHandoff,
                FrameResume::Client(InterruptedFrame::ChecksumModal),
                FrameResume::Client(InterruptedFrame::NetworkLeave),
                FrameResume::Client(InterruptedFrame::TriggerMovie),
            ] {
                for replay in [false, true] {
                    for network in [false, true] {
                        assert_eq!(runs_on_frame(lane, resume, replay, network),
                            lane == TickLane::Ordinary && resume == FrameResume::None
                                && !replay && !network);
                    }
                }
            }
        }
    }

    #[test]
    fn autoplay_v4_paused_session_is_read_only_for_world() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini("")).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        sim.install_session_mode(ScenarioGameMode::Skirmish);
        let brain = ScriptedPolicy::from_pairs([(0, Command::Cheer)]);
        let mut session = AutoplaySession::new(AutoPlayHost::new(Box::new(brain), owner, 8));
        let mut projection = SidebarProjectionState::default();
        for grouped_only in [false, true] {
            session.set_domains(AutoPlayDomains { grouped_only, ..AutoPlayDomains::NONE });
            assert!(!session.may_write_world());
            assert!(session.step(&mut sim, &rules, &mut projection).is_empty());
            assert!(sim.pending_command_snapshot().is_empty());
        }
        for domains in [
            AutoPlayDomains { production: true, ..AutoPlayDomains::NONE },
            AutoPlayDomains { forces: true, ..AutoPlayDomains::NONE },
            AutoPlayDomains { abilities: true, ..AutoPlayDomains::NONE },
        ] {
            session.set_domains(domains);
            assert!(session.may_write_world());
        }
        session.set_domains(AutoPlayDomains::ALL);
        assert_eq!(session.step(&mut sim, &rules, &mut projection), vec![Command::Cheer]);
    }

    #[test]
    fn autoplay_v4_session_queues_on_resume_from_pause() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini("")).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        sim.install_session_mode(ScenarioGameMode::Skirmish);
        let brain = ScriptedPolicy::from_pairs([(0, Command::Cheer)]);
        let mut session = AutoplaySession::new(AutoPlayHost::new(Box::new(brain), owner, 8));
        let mut projection = SidebarProjectionState::default();
        session.set_domains(AutoPlayDomains::NONE);
        assert!(session.step(&mut sim, &rules, &mut projection).is_empty());
        assert!(sim.pending_command_snapshot().is_empty());
        session.set_domains(AutoPlayDomains::ALL);
        // The wrong house must not consume the script or issue any order.
        sim.session_mut_for_test().set_current_house_for_test(None);
        assert!(session.step(&mut sim, &rules, &mut projection).is_empty());
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        sim.install_session_mode(ScenarioGameMode::Lan);
        assert!(session.step(&mut sim, &rules, &mut projection).is_empty());
        sim.install_session_mode(ScenarioGameMode::Skirmish);
        assert_eq!(session.step(&mut sim, &rules, &mut projection), vec![Command::Cheer]);
        assert!(sim.pending_command_snapshot().iter().any(|envelope|
            envelope.owner == owner && envelope.payload == Command::Cheer));
        assert!(session.step(&mut sim, &rules, &mut projection).is_empty());
    }
}
