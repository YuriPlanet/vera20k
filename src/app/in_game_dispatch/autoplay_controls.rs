//! Auto play hotkey handlers (`Layer::Entry`).
//!
//! These live above the input crate on purpose: they install and toggle a
//! whole match session, choose the policy brain and post to the message lane.
//! The input layer only carries the raw key command and must not own any of
//! that state.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;

/// How many commands one agent may issue in a frame. No native equivalent is
/// known — gamemd has no auto play — so this caps VERA's own path rather than
/// reproducing a limit.
///
/// It is no longer a hand: an eight-command frame is a player's click rate, and
/// the agent is not clicking. At eight, an army of a hundred units waited
/// thirteen frames for its turn and the frame's allowance went to whichever
/// step ran first — measured on the pinned match, raising it alone moved the win
/// from tick 35 726 to 29 238. The number here is a safety valve against a
/// pathological frame, not a fairness rule: fog and reaction are where honesty
/// lives now, and per-object rate limits in the board keep a single unit from
/// being re-tasked every frame.
const AUTO_PLAY_COMMANDS_PER_FRAME: usize = 512;

/// The retail policy's own generator seed. The policy's draws belong to it, not
/// to a simulation stream, so a fixed seed keeps an unattended match
/// reproducible frame for frame.
const AUTO_PLAY_POLICY_SEED: u64 = 0x5EED_2_1;

/// VERA's own: auto play runs exactly while a host is installed, so there is no
/// second switch that has to be kept in step with it. Installing brings all
/// three halves — building, forces and abilities — on, and the master key is
/// all-or-nothing: from a host that is missing any switch it turns all three
/// on, and from a host that has them all it takes the host down.
pub(crate) fn toggle_auto_play(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    if let Some(host) = match_state.auto_play.as_mut() {
        let mut domains = host.domains();
        domains.toggle_master();
        // Keep the session, its scope and its task history while paused.
        // Dropping the host would reset the fifth key and all three work
        // switches when the player presses Global again.
        host.set_domains(domains);
    } else {
        install_auto_play(match_state, crate::sim::control::board::AutoPlayDomains::ALL);
    }
    post_auto_play_state(
        platform, renderer, diag, frontend, match_state, rules_source, shell_rules, settings,
    );
}

/// Install a session running `domains`. `false` when there is no house to drive.
fn install_auto_play(
    match_state: &mut MatchState,
    domains: crate::sim::control::board::AutoPlayDomains,
) -> bool {
    if match_state.match_diagnostics.is_replay_playback() || match_state.live_network.is_some() {
        return false;
    }
    let Some(owner) = match_state
        .sim_runtime
        .runtime()
        .filter(|runtime| {
            runtime.simulation.session().game_mode().is_single_player()
                && !runtime.simulation.session().has_custom_control_grants()
        })
        .and_then(|runtime| runtime.simulation.session().current_house())
    else {
        return false;
    };
    // The assist is the default and plays the native BasePlan through the same
    // command path a player uses. `VERA20K_BRAIN=v2` selects the policy crate
    // outside the engine, which has not reached parity, so one build shows both.
    let brain: Box<dyn crate::sim::control::brain::Brain> =
        if std::env::var("VERA20K_BRAIN").is_ok_and(|value| value.eq_ignore_ascii_case("v2")) {
            match match_state.sim_runtime.runtime() {
                Some(runtime) => Box::new(autoplay::policy::Policy::new(&runtime.resources.rules)),
                None => Box::new(crate::sim::strategy::assist::AssistBrain::new(
                    AUTO_PLAY_POLICY_SEED,
                )),
            }
        } else {
            Box::new(crate::sim::strategy::assist::AssistBrain::new(
                AUTO_PLAY_POLICY_SEED,
            ))
        };
    let mut session = crate::app::match_runtime::autoplay_session::AutoplaySession::new(
        crate::sim::autoplay::AutoPlayHost::new(brain, owner, AUTO_PLAY_COMMANDS_PER_FRAME),
    );
    session.set_domains(domains);
    match_state.auto_play = Some(session);
    true
}

/// Four distinct choices: three work domains and a pure *player group*
/// scope switch. Pressing the fifth key while paused creates a paused session
/// with the new scope: no production/forces/ability domain is enabled by it.
/// A paused host remains alive so Global can restore the three domains without
/// forgetting the fifth key or resetting the strategy's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoPlaySwitch {
    Production,
    Forces,
    Abilities,
    GroupScope,
}

pub(crate) fn toggle_auto_play_switch(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    switch: AutoPlaySwitch,
) {
    if match_state.auto_play.is_none() {
        let mut domains = crate::sim::control::board::AutoPlayDomains::NONE;
        match switch {
            AutoPlaySwitch::Production => domains.production = true,
            AutoPlaySwitch::Forces => domains.forces = true,
            AutoPlaySwitch::Abilities => domains.abilities = true,
            AutoPlaySwitch::GroupScope => domains.grouped_only = true,
        }
        install_auto_play(match_state, domains);
    } else if let Some(host) = match_state.auto_play.as_mut() {
        let mut domains = host.domains();
        match switch {
            AutoPlaySwitch::Production => domains.production = !domains.production,
            AutoPlaySwitch::Forces => domains.forces = !domains.forces,
            AutoPlaySwitch::Abilities => domains.abilities = !domains.abilities,
            AutoPlaySwitch::GroupScope => domains.grouped_only = !domains.grouped_only,
        }
        host.set_domains(domains);
    }
    post_auto_play_state(
        platform, renderer, diag, frontend, match_state, rules_source, shell_rules, settings,
    );
}

/// Explicit object reservation is a separate key, not a change to group scope.
pub(crate) fn toggle_auto_play_manual_selection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let selected = crate::app::input::dispatch::selected_in_order(
        &match_state.input,
        &match_state.sim_runtime,
        rules,
    );
    let message = if selected.is_empty() {
        crate::i18n::tr("VERA:AutoPlayManualPick")
    } else if match_state.auto_play.is_none()
        && !install_auto_play(match_state, crate::sim::control::board::AutoPlayDomains::NONE)
    {
        crate::i18n::tr("VERA:AutoPlayOfflineOnly")
    } else {
        let result = if let (Some(session), Some(runtime)) =
            (match_state.auto_play.as_mut(), match_state.sim_runtime.runtime())
        {
            session.toggle_manual_reservation(&runtime.simulation, &runtime.resources.rules, &selected)
        } else {
            None
        };
        match result {
            Some((true, n)) => crate::i18n::tr_fill("VERA:AutoPlayManualReserved", &[("count", &n)]),
            Some((false, n)) => crate::i18n::tr_fill("VERA:AutoPlayManualReturned", &[("count", &n)]),
            None => crate::i18n::tr("VERA:AutoPlayManualEmpty"),
        }
    };
    let mut ctx = match_state.message_ctx(
        platform, renderer, diag, frontend, rules_source, shell_rules, settings,
    );
    crate::app::input::messages::post_selection_navigation_text(&mut ctx, &message);
}

/// Report which switches are on. A toggle gives no other sign it fired, and
/// this is the message sink that takes plain text rather than a CSF template.
fn post_auto_play_state(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) {
    let message = match match_state.auto_play.as_ref() {
        Some(host) => {
            let scope = if host.domains().grouped_only {
                ", grouped only"
            } else {
                ", ungrouped only"
            };
            let (reserved, leases) = host.manual_counts();
            let effective = host.effective_work();
            format!(
                "Auto play: {} ({}){}; manual={reserved}, input hold={leases}; active: {}",
                host.domains().describe(),
                host.policy_name(),
                scope,
                effective.describe()
            )
        }
        None => crate::i18n::tr("VERA:AutoPlayOfflineOnly"),
    };
    let mut ctx = match_state.message_ctx(
        platform, renderer, diag, frontend, rules_source, shell_rules, settings,
    );
    crate::app::input::messages::post_selection_navigation_text(&mut ctx, &message);
}
