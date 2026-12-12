//! Shared production in-game menu (B5/BBA/FF) and B6 physical-input capture:
//! B6 presented, then optionally Leave (ending at queued EXIT, after a
//! queued DESTRUCT beside Observe), campaign Restart (ending at the raised
//! restart request) or network Observe (ending at the queued DESTRUCT with
//! the match still running).
use super::*;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::abort::{AbortButton, AbortSecondary};
use crate::ui::shell::pause_menu::{PauseMenuButton, PauseMenuTemplate};

fn menu_dialog(menus: &crate::app::input::menus_state::MatchMenusState) -> u32 {
    match crate::app::input::pause_menu::current_template(menus) {
        PauseMenuTemplate::Offline => 0xb5,
        PauseMenuTemplate::Network => 0xbba,
        PauseMenuTemplate::Internet => 0xff,
    }
}

pub(in super::super) fn current_pause_layout(
    host: &dyn ShellCaptureHost,
) -> Option<crate::ui::shell::pause_menu::PauseMenuLayout> {
    let owners = host.owners();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            owners.frontend.chrome.shell_route(),
            owners.frontend.chrome.screen(),
        ),
        owners.shell_rules,
        owners.match_state.sim_runtime.rules(),
    );
    crate::app::input::pause_menu::current_layout(
        owners.platform,
        owners.renderer,
        owners.frontend.chrome.screen(),
        owners.match_state.sim_runtime,
        owners.match_state.match_presentation,
        owners.match_state.live_network,
        owners.match_state.menus,
        rules,
        owners.settings,
    )
}

/// Follow a setting by its visible button, including pages that share the same row.
pub(in super::super) fn click_setting(
    host: &mut dyn ShellCaptureHost,
    button: crate::ui::main_menu_dialogs::options::LauncherButton,
) -> Result<[i32; 2]> {
    let rect = {
        let owners = host.owners();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                owners.frontend.chrome.shell_route(),
                owners.frontend.chrome.screen(),
            ),
            owners.shell_rules,
            owners.match_state.sim_runtime.rules(),
        );
        crate::app::input::pause_menu::options_page_layout(
            owners.platform,
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.sim_runtime,
            owners.match_state.match_presentation,
            owners.match_state.live_network,
            owners.match_state.menus,
            rules,
            owners.settings,
        )
        .and_then(|layout| layout.button_rect(button))
        .with_context(|| format!("no visible settings button {button:?}"))?
    };
    Ok(click_in_game(host, rect))
}

/// The local House's queued DESTRUCT records.
fn queued_destructs(sim_runtime: &SimHost) -> Result<usize> {
    let sim = &sim_runtime
        .runtime()
        .context("abort lost its installed runtime")?
        .simulation;
    Ok(sim
        .pending_command_snapshot()
        .iter()
        .filter(|command| {
            matches!(command.payload, crate::sim::command::Command::Destruct)
                && Some(command.owner) == sim.session().current_house()
        })
        .count())
}
use winit::event::{ElementState, MouseButton};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AbortInputPhase {
    AwaitMenu,
    Menu,
    AbortPressed,
    Modal,
    ChoicePressed,
    /// A WOL tournament's B5 Abort opened the Surrender box (state 2).
    SurrenderBox,
    SurrenderOkPressed,
    Queued,
}
pub(in super::super) struct AbortReturnInput {
    phase: AbortInputPhase,
    /// The B6 button to press, or none to stop once B6 has presented.
    choice: Option<AbortButton>,
    /// Stop on the presented menu instead of pressing Abort; on FF, first
    /// open the Game Options page, which FF's group heads, and jump its speed
    /// trackbar to the fastest end.
    stop_at_menu: bool,
    /// Abort opens the Surrender box instead of B6: `Some(true)` presses
    /// its OK, `Some(false)` stops once it has presented.
    surrender: Option<bool>,
}
/// Where an [`AbortReturnInput`] route ends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum AbortGoal {
    /// Stop on the presented menu; on FF, first open the Game Options page
    /// and jump its speed trackbar to the fastest end.
    Menu,
    /// Press Abort, then this B6 button, or stop once B6 has presented.
    Choose(Option<AbortButton>),
    /// A WOL tournament game's Abort: the Surrender box, then OK
    /// (`press_ok`) or a stop once it has presented.
    Surrender { press_ok: bool },
}
impl AbortReturnInput {
    /// Ordinary Escape toward `goal`. `exact_step` advances the offline
    /// exact-step owner until B5 opens; without it (a capture whose match the
    /// ordinary frame loop runs, or a live peer that may advance only through
    /// its normal frame boundary) the route waits for the menu the loop's
    /// next tick opens.
    pub(in super::super) fn begin(
        host: &mut dyn ShellCaptureHost,
        route: &mut Vec<Value>,
        frame: u32,
        goal: AbortGoal,
        exact_step: bool,
    ) -> Result<Self> {
        let choice = match goal {
            AbortGoal::Choose(choice) => choice,
            AbortGoal::Menu | AbortGoal::Surrender { .. } => None,
        };
        let mut input = Self::begin_mode(host, route, frame, choice, exact_step)?;
        input.stop_at_menu = goal == AbortGoal::Menu;
        if let AbortGoal::Surrender { press_ok } = goal {
            input.surrender = Some(press_ok);
        }
        Ok(input)
    }

    fn begin_mode(
        host: &mut dyn ShellCaptureHost,
        route: &mut Vec<Value>,
        frame: u32,
        choice: Option<AbortButton>,
        advance: bool,
    ) -> Result<Self> {
        // Queue_Options647040 publishes an event; EventClass4C7929..4C7939
        // opens the menu only when that event executes. Network diagnostics
        // await the ordinary frame owner, as live Observe already does; their
        // frozen MatchSession start is not an offline exact-step L0 receipt.
        let advance = {
            let owners = host.owners();
            // Ordinary world Escape resolves the actual binding before
            // Options enters B5, exactly as the window handler does.
            ensure!(
                owners.platform.modifiers.live().is_empty(),
                "pause menu requires bare Escape"
            );
            advance && !owners.match_state.session_mode().is_network()
        };
        let escape = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape);
        entry::in_game_key_edge(
            host,
            winit::keyboard::KeyCode::Escape,
            &escape,
            &escape,
            winit::keyboard::KeyLocation::Standard,
            winit::event::ElementState::Pressed,
            false,
            None,
            false,
        );
        // Queue_Options647040 publishes an OPTIONS event. Its ordinary
        // EventClass tail, rather than the key edge, requests the modal.
        if advance
            && host.owners().match_state.menus.in_game_menu()
                != crate::ui::pause_menu::InGameMenuState::Menu
        {
            entry::advance_in_game_runtime_exact_step(host)?;
        }
        let dialog = {
            let owners = host.owners();
            ensure!(
                !advance
                    || owners.match_state.menus.in_game_menu()
                        == crate::ui::pause_menu::InGameMenuState::Menu,
                "ordinary Escape did not open B5"
            );
            menu_dialog(owners.match_state.menus)
        };
        route.push(json!({"frame": frame, "action": "Escape press", "dialog": dialog}));
        Ok(Self {
            phase: if advance {
                AbortInputPhase::Menu
            } else {
                AbortInputPhase::AwaitMenu
            },
            choice,
            stop_at_menu: false,
            surrender: None,
        })
    }
    pub(in super::super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        route: &mut Vec<Value>,
        frame: u32,
    ) -> Result<bool> {
        if self.phase == AbortInputPhase::AwaitMenu {
            if host.owners().match_state.menus.in_game_menu() != InGameMenuState::Menu {
                return Ok(false);
            }
            self.phase = AbortInputPhase::Menu;
        }
        let current_abort_layout = |host: &dyn ShellCaptureHost| {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            crate::app::input::abort::current_abort_layout(
                owners.platform,
                owners.renderer,
                owners.frontend.chrome.screen(),
                owners.match_state.sim_runtime,
                owners.match_state.match_presentation,
                owners.match_state.menus,
                rules,
                owners.settings,
            )
        };
        match self.phase {
            AbortInputPhase::AwaitMenu => unreachable!("menu wait returned above"),
            AbortInputPhase::Menu => {
                let (dialog, paused_at_event) = {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Menu
                            && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                                owners.platform,
                                owners.renderer,
                                owners.shell_art,
                                owners.frontend.chrome.screen(),
                                owners.match_state.sim_runtime,
                                owners.match_state.match_presentation,
                                owners.match_state.menus,
                                rules,
                                owners.settings,
                            ),
                        "the in-game menu did not present with its required loaded artwork"
                    );
                    (
                        menu_dialog(owners.match_state.menus),
                        owners.match_state.paused(),
                    )
                };
                // The window handler's modal branch consumes the press. Its
                // paused Escape release reaches this existing KeyEdge owner.
                let escape = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape);
                entry::in_game_key_edge(
                    host,
                    winit::keyboard::KeyCode::Escape,
                    &escape,
                    &escape,
                    winit::keyboard::KeyLocation::Standard,
                    ElementState::Released,
                    false,
                    None,
                    paused_at_event,
                );
                route.push(json!({"frame": frame, "action": "Escape release", "dialog": dialog}));
                route.push(
                    json!({"frame": frame, "action": "pause menu presented", "dialog": dialog}),
                );
                let mut layout =
                    current_pause_layout(host).context("B5 has no loaded hit geometry")?;
                if self.stop_at_menu {
                    let internet = host.owners().match_state.menus.pause_menu_template()
                        == crate::ui::shell::pause_menu::PauseMenuTemplate::Internet;
                    if internet {
                        use crate::ui::main_menu_dialogs::options::{Category, LauncherButton};
                        let rect = layout
                            .button(PauseMenuButton::GameControls)
                            .context("missing Game Controls")?;
                        let point = click_in_game(host, rect);
                        route.push(json!({"frame": frame, "action": "Game Controls",
                            "dialog": dialog, "point": point}));
                        for (step, button) in [
                            ("Options", LauncherButton::InGameOptions),
                            (
                                "Game Options page",
                                LauncherButton::Category(Category::Gameplay),
                            ),
                        ] {
                            let point = click_setting(host, button)?;
                            route.push(json!({"frame": frame, "action": step,
                                "dialog": dialog, "point": point}));
                        }
                        layout = current_pause_layout(host).context("missing Internet controls")?;
                        let internet = layout.internet.context(
                            "FF's Game Options page has no Internet Game Controls group",
                        )?;
                        use crate::ui::shell::pause_menu::InternetSlider;
                        let rect = internet.sliders[InternetSlider::Speed as usize];
                        // The admitted strip's last pixel row, beside the
                        // value plaque: a jump to the fastest position.
                        let target = crate::ui::shell::geom::RectPx::new(
                            rect.x + rect.w - 52,
                            rect.y + rect.h - 2,
                            1,
                            1,
                        );
                        let point = click_in_game(host, target);
                        let pause = *host.owners().match_state.menus.internet_pause();
                        ensure!(
                            pause.positions[InternetSlider::Speed as usize]
                                == InternetSlider::Speed.range().max,
                            "physical FF speed jump did not reach the fastest position"
                        );
                        route.push(json!({"frame": frame, "action": "speed trackbar jump",
                            "dialog": dialog, "point": point, "positions": pause.positions}));
                    }
                    {
                        let owners = host.owners_mut();
                        MoviesCapture::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    self.phase = AbortInputPhase::Queued;
                    return Ok(true);
                }
                let press = PauseMenuButton::Abort;
                let rect = layout
                    .button(press)
                    .with_context(|| format!("the in-game menu has no {press:?}"))?;
                let point = press_in_game(host, rect);
                {
                    let owners = host.owners();
                    ensure!(
                        crate::app::input::pause_menu::button_states(
                            owners.match_state.sim_runtime,
                            owners.match_state.match_presentation,
                            owners.match_state.live_network,
                            owners.match_state.menus,
                        )[press as usize]
                            .pressed,
                        "physical {press:?} press missed its loaded control"
                    );
                }
                route.push(
                    json!({"frame": frame, "action": format!("{press:?} press"), "dialog": dialog,
                    "point": point, "rect": [rect.x, rect.y, rect.w, rect.h]}),
                );
                self.phase = AbortInputPhase::AbortPressed;
            }
            AbortInputPhase::AbortPressed => {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Menu
                            && crate::app::input::pause_menu::button_states(
                                owners.match_state.sim_runtime,
                                owners.match_state.match_presentation,
                                owners.match_state.live_network,
                                owners.match_state.menus,
                            )[PauseMenuButton::Abort as usize]
                                .pressed,
                        "the menu press changed before its presented release"
                    );
                }
                entry::handle_mouse_input(host, MouseButton::Left, ElementState::Released);
                if self.surrender.is_some() {
                    ensure!(
                        host.owners().match_state.menus.in_game_menu()
                            == InGameMenuState::Surrender,
                        "a tournament game's B5 Abort release did not open the Surrender box"
                    );
                    route.push(json!({"frame": frame, "action": "Abort release",
                        "state": 2, "dialog": 0x120}));
                    self.phase = AbortInputPhase::SurrenderBox;
                    return Ok(false);
                }
                let dialog = {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::AbortConfirm,
                        "physical B5 Abort release did not open B6"
                    );
                    menu_dialog(owners.match_state.menus)
                };
                route.push(json!({"frame": frame, "action": "Abort release",
                    "dialog": dialog}));
                self.phase = AbortInputPhase::Modal;
            }
            AbortInputPhase::Modal => {
                {
                    let owners = host.owners();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::AbortConfirm
                            && crate::app::frontend::skirmish_shell_render::native_in_game_shell_active(
                                owners.platform,
                                owners.renderer,
                                owners.shell_art,
                                owners.frontend.chrome.screen(),
                                owners.match_state.sim_runtime,
                                owners.match_state.match_presentation,
                                owners.match_state.menus,
                                rules,
                                owners.settings,
                            ),
                        "B6 did not present with its required loaded artwork"
                    );
                }
                let layout = current_abort_layout(host).context("B6 has no loaded geometry")?;
                route.push(
                    json!({"frame": frame, "action": "abort modal presented", "dialog": 0xb6,
                    "secondary": format!("{:?}", layout.secondary_kind),
                    "buttons": layout.buttons().map(|(button, rect)| json!({
                        "button": format!("{button:?}"), "rect": [rect.x, rect.y, rect.w, rect.h]}))
                        .collect::<Vec<_>>()}),
                );
                let Some(choice) = self.choice else {
                    {
                        let owners = host.owners_mut();
                        MoviesCapture::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    self.phase = AbortInputPhase::Queued;
                    return Ok(true);
                };
                let rect = layout
                    .button(choice)
                    .with_context(|| format!("B6 does not show {choice:?}"))?;
                let point = press_in_game(host, rect);
                ensure!(
                    crate::app::input::dialog_page::pressed(
                        host.owners().match_state.match_presentation.dialog_ui(),
                        choice.id()
                    ),
                    "physical B6 {choice:?} press missed its loaded control"
                );
                route.push(
                    json!({"frame": frame, "action": format!("{choice:?} press"), "dialog": 0xb6,
                    "point": point, "rect": [rect.x, rect.y, rect.w, rect.h]}),
                );
                self.phase = AbortInputPhase::ChoicePressed;
            }
            AbortInputPhase::SurrenderBox => {
                let layout = {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Surrender
                            && owners.shell_art.skirmish_chrome().is_some(),
                        "the Surrender box did not present with its loaded artwork"
                    );
                    crate::app::input::surrender::layout(
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                    )
                };
                route.push(json!({"frame": frame, "action": "Surrender box presented",
                    "dialog": 0x120, "rect": [layout.dialog.x, layout.dialog.y,
                    layout.dialog.w, layout.dialog.h]}));
                if self.surrender != Some(true) {
                    {
                        let owners = host.owners_mut();
                        MoviesCapture::restore_neutral_pointer(
                            &owners.renderer.gpu,
                            owners.match_state.input,
                        );
                    }
                    self.phase = AbortInputPhase::Queued;
                    return Ok(true);
                }
                let point = press_in_game(host, layout.button(0));
                ensure!(
                    crate::app::input::surrender::pressed(
                        host.owners().match_state.match_presentation,
                        crate::app::input::surrender::SurrenderButton::Ok
                    ),
                    "the Surrender OK press missed its control"
                );
                route.push(json!({"frame": frame, "action": "Surrender OK press",
                    "point": point}));
                self.phase = AbortInputPhase::SurrenderOkPressed;
            }
            AbortInputPhase::SurrenderOkPressed => {
                entry::handle_mouse_input(host, MouseButton::Left, ElementState::Released);
                {
                    let owners = host.owners();
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("Surrender lost its installed runtime")?
                        .simulation;
                    let exits = sim
                        .pending_command_snapshot()
                        .into_iter()
                        .filter(|command| {
                            matches!(command.payload, crate::sim::command::Command::ExitMatch)
                                && Some(command.owner) == sim.session().current_house()
                        })
                        .count();
                    let destructs = queued_destructs(owners.match_state.sim_runtime)?;
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Closed
                            && !owners.match_state.menus.modal_latch()
                            && exits == 1
                            && destructs == 1,
                        "Surrender OK must queue the player's DESTRUCT and EXIT: {exits} EXIT, \
                         {destructs} DESTRUCT"
                    );
                }
                route.push(json!({"frame": frame, "action": "Surrender OK release",
                    "destruct_queued": true, "exit_queued": true}));
                {
                    let owners = host.owners_mut();
                    MoviesCapture::restore_neutral_pointer(
                        &owners.renderer.gpu,
                        owners.match_state.input,
                    );
                }
                self.phase = AbortInputPhase::Queued;
                return Ok(true);
            }
            AbortInputPhase::ChoicePressed if self.choice == Some(AbortButton::Secondary) => {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::AbortConfirm
                            && crate::app::input::dialog_page::pressed(
                                owners.match_state.match_presentation.dialog_ui(),
                                AbortButton::Secondary.id()
                            ),
                        "B6 secondary capture changed before its presented press/release"
                    );
                }
                let secondary = current_abort_layout(host)
                    .context("B6 has no loaded geometry")?
                    .secondary_kind;
                entry::handle_mouse_input(host, MouseButton::Left, ElementState::Released);
                if secondary == AbortSecondary::Observe {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Closed
                            && !owners.match_state.menus.modal_latch()
                            && queued_destructs(owners.match_state.sim_runtime)? == 1,
                        "physical Observe did not close B6, clear the latch and queue DESTRUCT"
                    );
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("Observe lost its installed runtime")?
                        .simulation;
                    ensure!(
                        !sim.pending_command_snapshot()
                            .iter()
                            .any(|command| matches!(
                                command.payload,
                                crate::sim::command::Command::ExitMatch
                            )),
                        "Observe queued EXIT"
                    );
                    route.push(
                        json!({"frame": frame, "action": "Observe release", "dialog": 0xb6,
                        "destruct_queued": true, "exit_queued": false, "latch": false}),
                    );
                } else {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Closed
                            && owners.match_state.control.scenario_restart_requested(),
                        "physical Restart did not close B6 and raise the restart request"
                    );
                    route.push(
                        json!({"frame": frame, "action": "Restart release", "dialog": 0xb6,
                        "restart_requested": true}),
                    );
                }
                {
                    let owners = host.owners_mut();
                    MoviesCapture::restore_neutral_pointer(
                        &owners.renderer.gpu,
                        owners.match_state.input,
                    );
                }
                self.phase = AbortInputPhase::Queued;
            }
            AbortInputPhase::ChoicePressed => {
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::AbortConfirm
                            && crate::app::input::dialog_page::pressed(
                                owners.match_state.match_presentation.dialog_ui(),
                                AbortButton::Leave.id()
                            ),
                        "B6 Leave capture changed before its presented press/release"
                    );
                    let runtime = owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("B6 lost its installed runtime")?;
                    ensure!(
                        !runtime
                            .simulation
                            .pending_command_snapshot()
                            .iter()
                            .any(|command| matches!(
                                command.payload,
                                crate::sim::command::Command::ExitMatch
                            )),
                        "an EXIT was already queued before physical Leave release"
                    );
                }
                let destructs = current_abort_layout(host)
                    .context("B6 has no loaded geometry")?
                    .secondary_kind
                    == AbortSecondary::Observe;
                entry::handle_mouse_input(host, MouseButton::Left, ElementState::Released);
                {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu() == InGameMenuState::Closed
                            && !owners.match_state.paused(),
                        "physical Leave did not release the ordinary modal pause"
                    );
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("Leave lost its installed runtime")?
                        .simulation;
                    let exits = sim
                        .pending_command_snapshot()
                        .into_iter()
                        .filter(|command| {
                            matches!(command.payload, crate::sim::command::Command::ExitMatch)
                        })
                        .collect::<Vec<_>>();
                    ensure!(
                        exits.len() == 1 && Some(exits[0].owner) == sim.session().current_house(),
                        "physical Leave did not queue exactly the current House's EXIT"
                    );
                    let exit = &exits[0];
                    ensure!(
                        !sim.quit_requested(),
                        "Leave confirmation executed EXIT instead of only queueing it"
                    );
                    let destruct_count = queued_destructs(owners.match_state.sim_runtime)?;
                    ensure!(
                        destruct_count == usize::from(destructs),
                        "Leave queued {destruct_count} DESTRUCT records; result {} expects {}",
                        if destructs { 3 } else { 2 },
                        usize::from(destructs)
                    );
                    route.push(
                        json!({"frame": frame, "action": "Leave release", "dialog": 0xb6,
                        "leave_result": if destructs { 3 } else { 2 }, "destruct_queued": destructs}),
                    );
                    route.push(json!({"frame": frame, "action": "EXIT queued", "queued_at_tick": sim.session().tick(),
                        "execute_tick": exit.execute_tick, "owner": sim.interner().resolve(exit.owner),
                        "owner_native_unique_id": sim.houses().get(&exit.owner).and_then(|house| house.native_unique_id()),
                        "modal_closed": !owners.match_state.paused(), "diagnostic_simulation_freeze": false,
                        "quit_requested": sim.quit_requested()}));
                }
                {
                    let owners = host.owners_mut();
                    MoviesCapture::restore_neutral_pointer(
                        &owners.renderer.gpu,
                        owners.match_state.input,
                    );
                }
                self.phase = AbortInputPhase::Queued;
            }
            AbortInputPhase::Queued => {}
        }
        Ok(self.phase == AbortInputPhase::Queued)
    }
}
