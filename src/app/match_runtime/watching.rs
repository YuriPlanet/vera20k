//! VERA watching (docs/en/Networking.md "Watching"): a watcher's game plays the
//! match's stream without a seat of its own. Every watched match starts in
//! Observer Mode (observer sidebar, full map, tactical radar), and Tab cycles
//! through the active players' views in House order and back to Observer Mode.
//! Its mouse moves only the view.

use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::shell_rules::{RulesSource, ShellRules};
use crate::net::live_commands::{LiveCommandSession, NetworkRecoveryStatus};
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

/// Narrow-borrow form of active watching check (`Layer::Input`).
pub fn active_parts(session: &MatchSession, live_network_present: bool) -> bool {
    session.local_connection_watches() && live_network_present
}

/// Whether the viewer sees the whole map in the observer's view.
pub fn whole_map_parts(
    sim_runtime: &SimHost,
    session: &MatchSession,
    live_network_present: bool,
) -> bool {
    sim_runtime.runtime().is_some_and(|runtime| {
        let sim_session = runtime.simulation.session();
        sim_session.replay_observer()
            || (active_parts(session, live_network_present) && sim_session.watcher_observes())
    })
}

/// A watcher still catching up to the match plays minutes of it at speed:
/// its sounds stay off meanwhile, as a returning player's do.
pub fn catching_up_parts(
    session: &MatchSession,
    live_network: Option<&LiveCommandSession>,
    sim_runtime: &SimHost,
    now_ms: u32,
) -> bool {
    let Some(live) = live_network else {
        return false;
    };
    if !active_parts(session, true) {
        return false;
    }
    let frame = sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.session().binary_frame());
    matches!(
        live.recovery_status(now_ms, frame),
        Some(NetworkRecoveryStatus::CatchingUp { .. })
    )
}

/// A player's view or the observer view of a live match or replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchView {
    /// A player's sidebar and sounds (`Simulation::follow_house`).
    Player(InternedId),
    /// The observer's sidebar, with the last player's sounds
    /// (`Simulation::observe`).
    Observer,
    ReplayObserver,
}

/// Presentation refresh facts emitted when a watcher switches views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchViewSwitched {
    pub whole_map: bool,
    pub radar_available: bool,
}

/// Outcome of handling one watcher key press (`Layer::Input`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchKeyOutcome {
    pub handled: bool,
    pub switched: Option<WatchViewSwitched>,
}

/// Action the Entry driver should run after a watcher mouse button edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchMouseAction {
    None,
    CentreRadarAtCursor,
    ResetViewDistance,
}

/// A watcher's own keys: Escape marks the live connection for exit, Tab moves
/// to the next view ([`next_view`]).
pub fn key_parts(
    sim_runtime: &mut SimHost,
    session: &MatchSession,
    live_network: Option<&mut LiveCommandSession>,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    code: KeyCode,
    pressed: bool,
    repeat: bool,
) -> WatchKeyOutcome {
    match code {
        KeyCode::Escape => {
            if pressed && !repeat && let Some(live) = live_network {
                // The next frame's network wait leaves the match
                // (`exit_awaits_unreachable_relay`).
                live.keep_running_for_exit();
            }
            WatchKeyOutcome {
                handled: true,
                switched: None,
            }
        }
        KeyCode::Tab => {
            let switched = if pressed && !repeat {
                let next = sim_runtime
                    .runtime()
                    .and_then(|runtime| next_view(&runtime.simulation));
                next.and_then(|view| {
                    switch_view_parts(
                        sim_runtime,
                        session,
                        live_network.is_some(),
                        rules_source,
                        shell_rules,
                        view,
                    )
                })
            } else {
                None
            };
            WatchKeyOutcome {
                handled: true,
                switched,
            }
        }
        _ => WatchKeyOutcome {
            handled: false,
            switched: None,
        },
    }
}

/// A watcher's mouse button edge on narrow input state + caller hit tests.
pub fn mouse_parts(
    input: &mut MatchInputState,
    over_minimap: bool,
    over_battlefield: bool,
    button: MouseButton,
    pressed: bool,
) -> WatchMouseAction {
    input.tactical_mouse_mut().record_viewer_button(button, pressed);
    if !pressed {
        return WatchMouseAction::None;
    }
    if over_minimap {
        return if matches!(button, MouseButton::Left | MouseButton::Right) {
            WatchMouseAction::CentreRadarAtCursor
        } else {
            WatchMouseAction::None
        };
    }
    match button {
        MouseButton::Right if over_battlefield && input.tactical_mouse().press_may_arm() => {
            let cursor = (input.cursor_x(), input.cursor_y());
            input.tactical_mouse_mut().begin_right_drag(cursor);
            WatchMouseAction::None
        }
        MouseButton::Middle => WatchMouseAction::ResetViewDistance,
        _ => WatchMouseAction::None,
    }
}

/// Switch the simulation's watched view and return presentation refresh facts.
pub fn switch_view_parts(
    sim_runtime: &mut SimHost,
    session: &MatchSession,
    live_network_present: bool,
    rules_source: RulesSource,
    shell_rules: &ShellRules,
    next: WatchView,
) -> Option<WatchViewSwitched> {
    let runtime = sim_runtime.write_sim(SimWrite::Presentation)?;
    if !show(&mut runtime.simulation, next) {
        return None;
    }
    // A spectator can change players while no simulation tick is running.
    // Prepare the new player's sight before the immediate redraw.
    if let WatchView::Player(owner) = next
        && runtime.simulation.session().uses_match_fog()
    {
        let name = runtime.simulation.interner().resolve(owner).to_owned();
        runtime
            .simulation
            .prepare_match_fog_view(&name, &runtime.resources.rules);
    }
    let whole_map = whole_map_parts(sim_runtime, session, live_network_present);
    let rules = crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules());
    let radar_available = whole_map
        || crate::app::match_runtime::tactical_queries::local_has_radar_for(sim_runtime, rules);
    Some(WatchViewSwitched {
        whole_map,
        radar_available,
    })
}

/// The view after the one shown: the next player still in the match
/// (undefeated players in House order, also one the computer plays for, but
/// no observer), after the last the
/// observer's sidebar, and after it the first player again. `None` on the
/// observer's sidebar when no player is left.
fn next_view(sim: &Simulation) -> Option<WatchView> {
    let players: Vec<InternedId> = sim
        .houses()
        .in_order()
        .filter(|house| {
            house.is_player_seat()
                && !house.is_defeated()
                && !sim.session().is_observer_house(house.name())
        })
        .map(|house| house.name())
        .collect();
    let session = sim.session();
    let first = players.first().map(|&owner| WatchView::Player(owner));
    if session.watcher_observes() {
        return first;
    }
    let current = session.current_house();
    Some(
        match players.iter().position(|owner| Some(*owner) == current) {
            Some(at) => players
                .get(at + 1)
                .map_or(WatchView::Observer, |&owner| WatchView::Player(owner)),
            None => first.unwrap_or(WatchView::Observer),
        },
    )
}

fn show(sim: &mut Simulation, view: WatchView) -> bool {
    match view {
        WatchView::Player(owner) => sim.follow_house(owner),
        WatchView::Observer => sim.observe(),
        WatchView::ReplayObserver => {
            sim.set_replay_observer(true);
            true
        }
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::app::match_runtime::tactical_queries::observer_houses;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode;

    fn tab(sim: &mut Simulation) -> WatchView {
        let view = next_view(sim).expect("Tab moves on");
        assert!(show(sim, view), "{view:?}");
        view
    }

    /// Tab moves through the players in House order, then to the observer's
    /// sidebar, which lists them, then to the first player again.
    #[test]
    fn tab_shows_the_observers_sidebar_after_the_last_player() {
        let mut sim = Simulation::with_seed(1);
        let [ann, bob] = ["Ann", "Bob"].map(|name| {
            let id = sim.intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(id, 0, None, true, 0, 10));
            id
        });
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Wol);
        session.set_current_house_for_test(Some(ann));
        sim.install_watcher();
        assert_eq!(tab(&mut sim), WatchView::Player(bob));
        assert_eq!(observer_houses(&sim, bob), None);
        assert_eq!(tab(&mut sim), WatchView::Observer);
        let listed: Vec<_> = observer_houses(&sim, bob)
            .expect("the observer's strip")
            .iter()
            .map(|house| house.house)
            .collect();
        assert_eq!(listed, [ann, bob]);
        assert_eq!(tab(&mut sim), WatchView::Player(ann));
        assert_eq!(observer_houses(&sim, ann), None);
    }

    /// Every watched match starts in Observer Mode; Tab cycles through each
    /// active player's view and back to Observer Mode.
    #[test]
    fn tab_cycles_from_observer_mode_through_players_and_back() {
        let mut sim = Simulation::with_seed(2);
        let [ann, bob] = ["Ann", "Bob"].map(|name| {
            let id = sim.intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(id, 0, None, true, 0, 10));
            id
        });
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Wol);
        session.set_current_house_for_test(Some(ann));
        sim.install_watcher();
        assert!(show(&mut sim, WatchView::Observer));
        assert!(sim.session().watcher_observes());
        assert_eq!(
            observer_houses(&sim, ann)
                .expect("starts in observer mode")
                .into_iter()
                .map(|house| house.house)
                .collect::<Vec<_>>(),
            [ann, bob]
        );

        assert_eq!(tab(&mut sim), WatchView::Player(ann));
        assert!(!sim.session().watcher_observes());
        assert_eq!(sim.session().current_house(), Some(ann));
        assert_eq!(observer_houses(&sim, ann), None);

        assert_eq!(tab(&mut sim), WatchView::Player(bob));
        assert!(!sim.session().watcher_observes());
        assert_eq!(sim.session().current_house(), Some(bob));
        assert_eq!(observer_houses(&sim, bob), None);

        assert_eq!(tab(&mut sim), WatchView::Observer);
        assert!(sim.session().watcher_observes());
        assert!(observer_houses(&sim, bob).is_some());

        assert_eq!(tab(&mut sim), WatchView::Player(ann));
        assert!(!sim.session().watcher_observes());
        assert_eq!(sim.session().current_house(), Some(ann));
    }

    /// In an AI-only watched match, Observer Mode has no human player view to
    /// cycle to and Tab leaves Observer Mode active.
    #[test]
    fn tab_stays_in_observer_mode_when_only_ai_play() {
        let mut sim = Simulation::with_seed(3);
        let obs = sim.intern("Observer");
        let ai = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(obs, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 0, None, false, 0, 10));
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Wol);
        session.install_observer_houses_for_test(vec![obs]);
        session.set_current_house_for_test(Some(obs));
        sim.install_watcher();
        assert!(show(&mut sim, WatchView::Observer));
        assert!(sim.session().watcher_observes());
        assert_eq!(next_view(&sim), None);
    }

    /// Observer Mode enables whole-map sight and tactical radar even before any
    /// player has built a radar structure; Tab to a player without radar drops
    /// both and Tab back to Observer Mode restores them.
    #[test]
    fn switch_view_parts_enables_whole_map_and_radar_in_observer_mode() {
        let mut sim = Simulation::with_seed(4);
        let [ann, bob] = ["Ann", "Bob"].map(|name| {
            let id = sim.intern(name);
            sim.houses_mut_for_test()
                .register(HouseState::new(id, 0, None, true, 0, 10));
            id
        });
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Wol);
        session.set_current_house_for_test(Some(ann));
        session.game_options_mut_for_test().fog_of_war = true;
        let mut fog = crate::sim::vision::FogState::new(8, 8);
        for player in [ann, bob] {
            fog.set_ground_bits_for_test(player, 3, 4, 0x08);
        }
        *sim.fog_mut_for_test() = fog;
        sim.install_watcher();

        let mut sim_host = SimHost::without_drivers_for_test();
        sim_host.install(Some(crate::sim::runtime::SimRuntime::from_simulation(sim)));
        let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        let mut match_session = MatchSession::default();
        match_session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
        match_session
            .accept_network_setup(launch, false, Some(7), false)
            .unwrap();
        match_session
            .admit_local_network_watcher(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                30_010,
            )))
            .unwrap();
        let shell_rules = ShellRules::new(None);

        let observer = switch_view_parts(
            &mut sim_host,
            &match_session,
            true,
            RulesSource::MatchThenShell,
            &shell_rules,
            WatchView::Observer,
        )
        .expect("enter observer mode");
        assert_eq!(
            observer,
            WatchViewSwitched {
                whole_map: true,
                radar_available: true,
            }
        );

        let ann_view = switch_view_parts(
            &mut sim_host,
            &match_session,
            true,
            RulesSource::MatchThenShell,
            &shell_rules,
            WatchView::Player(ann),
        )
        .expect("tab to player 1");
        let prepared = |host: &SimHost, player| {
            host.runtime()
                .unwrap()
                .simulation
                .fog()
                .client_sight(player)
                .is_match_view()
        };
        assert!(prepared(&sim_host, ann));
        assert!(!prepared(&sim_host, bob));
        assert_eq!(
            ann_view,
            WatchViewSwitched {
                whole_map: false,
                radar_available: false,
            }
        );

        let bob_view = switch_view_parts(
            &mut sim_host,
            &match_session,
            true,
            RulesSource::MatchThenShell,
            &shell_rules,
            WatchView::Player(bob),
        )
        .expect("tab to player 2");
        assert!(!prepared(&sim_host, ann));
        assert!(prepared(&sim_host, bob));
        assert_eq!(
            bob_view,
            WatchViewSwitched {
                whole_map: false,
                radar_available: false,
            }
        );

        let back = switch_view_parts(
            &mut sim_host,
            &match_session,
            true,
            RulesSource::MatchThenShell,
            &shell_rules,
            WatchView::Observer,
        )
        .expect("tab back to observer mode");
        assert_eq!(
            back,
            WatchViewSwitched {
                whole_map: true,
                radar_available: true,
            }
        );
    }
}
