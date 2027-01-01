//! In-game LAN social/diplomacy capture steps (alliances, chat, and taunts).

use super::*;

impl LanCapture {
    /// One frame of the alliance capture.
    pub(super) fn ally_step(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        step: u8,
    ) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        fn allied(host: &dyn ShellCaptureHost, asker: usize, other: usize) -> Result<bool> {
            let owners = host.owners();
            let sim = &owners
                .match_state
                .sim_runtime
                .runtime()
                .context("running match")?
                .simulation;
            let order = sim.houses().order();
            Ok(crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(sim.house_alliances()),
                sim.interner(),
                order[asker],
                order[other],
            ))
        }
        fn row(
            host: &dyn ShellCaptureHost,
        ) -> Option<crate::ui::shell::diplomacy::DiplomacyAlliesBox> {
            let owners = host.owners();
            diplomacy_view_of(
                &owners.frontend,
                owners.maps,
                &owners.match_state,
                owners.shell_rules,
                owners.strings,
            )
            .rows[1]
                .as_ref()
                .and_then(|row| row.allies)
        }
        match step {
            0 => {
                super::super::skirmish::press_diplomacy_tab(host)?;
                self.phase = LanPhase::Ally(1);
            }
            1 => {
                let (allies_rect, return_rect) = {
                    let owners = host.owners();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let layout = diplomacy::layout(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        owners.match_state.sim_runtime,
                        owners.match_state.match_presentation,
                        owners.match_state.menus,
                        rules,
                        owners.settings,
                    )
                    .context("0x73 has no hit geometry")?;
                    (
                        layout.control_rect(DiplomacyControl::Allies(1)),
                        layout.control_rect(DiplomacyControl::Return),
                    )
                };
                let before = row(host).context("no Allies box on the peer row")?;
                ensure!(
                    before.enabled && !before.checked && !before.partner,
                    "peer Allies box {before:?}"
                );
                let point = click_in_game(host, allies_rect);
                ensure!(
                    row(host) == Some(before),
                    "the box changed before the event executed"
                );
                // The open dialog runs network-modal frames, which hold the
                // queued event; Return lets it execute.
                let back = click_in_game(host, return_rect);
                self.route
                    .push(json!({"frame":frame,"action":"Allies box pressed, Return",
                    "point":point,"return":back}));
                self.phase = LanPhase::Ally(2);
            }
            2 => {
                if !allied(host, 0, 1)? {
                    return Ok(());
                }
                ensure!(!allied(host, 1, 0)?, "the alliance formed both ways");
                queue_peer_command(
                    &mut host.owners_mut().match_state,
                    1,
                    crate::sim::command::Command::Ally { house_index: 0 },
                )?;
                self.route.push(json!({"frame":frame,
                    "action":"ALLY executed; controlled peer ALLY delivered"}));
                self.phase = LanPhase::Ally(3);
            }
            3 => {
                if !allied(host, 1, 0)? {
                    return Ok(());
                }
                let rows = {
                    let owners = host.owners();
                    let sim = &owners
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("running match")?
                        .simulation;
                    let order = sim.houses().order().to_vec();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let name = |index: usize| {
                        crate::app::match_protocol::house_ui::house_ui_name(
                            owners.match_state.sim_runtime,
                            rules,
                            owners.strings,
                            order[index],
                        )
                        .unwrap_or_default()
                    };
                    let template = owners.strings.label("TXT_HAS_ALLIED", "TXT_HAS_ALLIED");
                    let line = |a: usize, b: usize| {
                        crate::assets::csf_file::format_csf(
                            &template,
                            &[
                                crate::assets::csf_file::CsfArg::Str(&name(a)),
                                crate::assets::csf_file::CsfArg::Str(&name(b)),
                            ],
                        )
                    };
                    let rows: Vec<String> = owners
                        .match_state
                        .messages
                        .list()
                        .messages()
                        .iter()
                        .map(|message| message.text.clone())
                        .collect();
                    let squash = |text: &str| text.split_whitespace().collect::<String>();
                    let joined = squash(&rows.concat());
                    ensure!(
                        joined.contains(&squash(&line(0, 1)))
                            && joined.contains(&squash(&line(1, 0))),
                        "alliance lines missing: {rows:?}"
                    );
                    rows
                };
                self.route
                    .push(json!({"frame":frame,"action":"mutual alliance","rows":rows}));
                super::super::skirmish::press_diplomacy_tab(host)?;
                self.phase = LanPhase::Ally(4);
            }
            4 => {
                let after = row(host).context("no Allies box")?;
                ensure!(after.checked && after.partner, "mutual box {after:?}");
                self.route
                    .push(json!({"frame":frame,"action":"0x73 reopened",
                    "box":{"checked":after.checked,"partner":after.partner}}));
                self.phase = LanPhase::Settle(2);
            }
            _ => {}
        }
        Ok(())
    }
    /// One frame of the in-battle chat capture.
    pub(super) fn chat_step(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        step: u8,
    ) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        use winit::keyboard::{Key, NamedKey};
        let host_name = self.inputs["host_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let peer = self.inputs["peer_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        fn rows(host: &dyn ShellCaptureHost) -> Vec<String> {
            host.owners()
                .match_state
                .messages
                .list()
                .messages()
                .iter()
                .map(|message| message.text.clone())
                .collect()
        }
        match step {
            0 => {
                let color = host
                    .owners()
                    .match_state
                    .session
                    .network_setup()
                    .and_then(|launch| launch.humans.get(1))
                    .map(|human| i32::from(human.slot.color_index))
                    .context("the peer's colour")?;
                entry::chat_receive_packet(host, &peer, color, "gg");
                let received = format!("{peer}:gg");
                ensure!(
                    rows(host).last() == Some(&received),
                    "received line missing: {:?}",
                    rows(host)
                );
                super::super::skirmish::press_diplomacy_tab(host)?;
                self.route
                    .push(json!({"frame":frame,"action":"chat packet received","row":received}));
                self.phase = LanPhase::Chat(1);
            }
            1 => {
                let (chat_rect, return_rect) = {
                    let owners = host.owners();
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let layout = diplomacy::layout(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        owners.match_state.sim_runtime,
                        owners.match_state.match_presentation,
                        owners.match_state.menus,
                        rules,
                        owners.settings,
                    )
                    .context("0x73 has no hit geometry")?;
                    (
                        layout.control_rect(DiplomacyControl::Chat(1)),
                        layout.control_rect(DiplomacyControl::Return),
                    )
                };
                fn checked(host: &dyn ShellCaptureHost) -> Option<bool> {
                    let owners = host.owners();
                    diplomacy_view_of(
                        &owners.frontend,
                        owners.maps,
                        &owners.match_state,
                        owners.shell_rules,
                        owners.strings,
                    )
                    .rows[1]
                        .as_ref()
                        .and_then(|row| row.chat)
                        .map(|chat| chat.checked)
                }
                ensure!(checked(host) == Some(true), "peer chat box not checked");
                let point = click_in_game(host, chat_rect);
                ensure!(
                    checked(host) == Some(false),
                    "the chat box click left it checked"
                );
                click_in_game(host, return_rect);
                self.route
                    .push(json!({"frame":frame,"action":"peer chat box cleared","point":point}));
                self.phase = LanPhase::Chat(2);
            }
            2 => {
                let prefix = {
                    let owners = host.owners();
                    ensure!(
                        owners.match_state.menus.in_game_menu()
                            == crate::ui::pause_menu::InGameMenuState::Closed,
                        "0x73 did not close"
                    );
                    crate::assets::csf_file::format_csf(
                        &owners.strings.label("TXT_FROM", "TXT_FROM"),
                        &[crate::assets::csf_file::CsfArg::Str(&host_name)],
                    )
                };
                fn line(
                    host: &mut dyn ShellCaptureHost,
                    open: winit::keyboard::Key,
                    text: &str,
                    send: bool,
                ) {
                    chat_key(host, KeyCode::Enter, &open, None);
                    for ch in text.chars() {
                        let unit = ch.to_string();
                        chat_key(
                            host,
                            KeyCode::KeyA,
                            &winit::keyboard::Key::Character(unit.as_str().into()),
                            Some(&unit),
                        );
                    }
                    if send {
                        chat_key(
                            host,
                            KeyCode::Enter,
                            &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
                            None,
                        );
                    }
                }
                // Enter: the chat-mask set, now empty of connected peers.
                line(host, Key::Named(NamedKey::Enter), "hi", true);
                let requests = host
                    .owners_mut()
                    .match_state
                    .session
                    .take_network_send_requests();
                ensure!(
                    !requests
                        .iter()
                        .any(|request| matches!(request, NetworkSendRequest::Chat { .. })),
                    "a line went to a cleared listener: {requests:?}"
                );
                let echo = format!("{host_name}:hi ");
                ensure!(
                    rows(host).last() == Some(&echo),
                    "local echo missing: {:?}",
                    rows(host)
                );
                // `\`: everyone.
                line(host, Key::Character("\\".into()), "all", true);
                let requests = host
                    .owners_mut()
                    .match_state
                    .session
                    .take_network_send_requests();
                ensure!(
                    requests.contains(&NetworkSendRequest::Chat {
                        recipients: vec![1],
                        text: "all ".into(),
                        scope: crate::net::lan_messages::ingame::ChatScope::All,
                    }),
                    "no chat packet to the peer: {requests:?}"
                );
                // VERA's `/pause`: sent as chat like any line, then answered
                // as a command; a LAN match has no shared pause.
                line(host, Key::Character("\\".into()), "/pause", true);
                let requests = host
                    .owners_mut()
                    .match_state
                    .session
                    .take_network_send_requests();
                ensure!(
                    requests.contains(&NetworkSendRequest::Chat {
                        recipients: vec![1],
                        text: "/pause ".into(),
                        scope: crate::net::lan_messages::ingame::ChatScope::All,
                    }),
                    "/pause did not go out as chat: {requests:?}"
                );
                let shown = rows(host);
                let echo = format!("{host_name}:/pause ");
                let after = shown
                    .iter()
                    .rposition(|row| *row == echo)
                    .map(|at| shown[at + 1..].concat().replace(' ', ""));
                let answer = crate::i18n::tr("VERA:PauseNotAvailable").replace(' ', "");
                ensure!(
                    after == Some(answer),
                    "/pause echo and answer rows: {shown:?}"
                );
                // Backspace: allies, left open for the frame.
                line(host, Key::Named(NamedKey::Backspace), "typing", false);
                let edit_text = host
                    .owners()
                    .match_state
                    .messages
                    .list()
                    .edit_line()
                    .context("no edit line")?
                    .text
                    .clone();
                ensure!(
                    edit_text == format!("{prefix}typing"),
                    "edit line {:?}",
                    edit_text
                );
                self.route.push(json!({"frame":frame,"action":"chat lines",
                    "rows":rows(host),"edit":edit_text}));
                // The rows type in at one unit per 16 ms; show them whole.
                self.phase = LanPhase::Settle(60);
            }
            _ => {}
        }
        Ok(())
    }
    /// One frame of the taunt capture.
    pub(super) fn taunt_step(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        step: u8,
    ) -> Result<()> {
        use crate::app::input::diplomacy;
        use crate::ui::shell::diplomacy::DiplomacyControl;
        use winit::keyboard::{Key, NamedKey};
        // Whether a taunt is sounding; `None` without an audio device.
        fn playing(host: &dyn ShellCaptureHost) -> Option<bool> {
            host.owners()
                .audio
                .sfx_player
                .as_ref()
                .map(|sfx| sfx.taunt_stream_busy())
        }
        fn taunts(host: &mut dyn ShellCaptureHost) -> Vec<NetworkSendRequest> {
            host.owners_mut()
                .match_state
                .session
                .take_network_send_requests()
                .into_iter()
                .filter(|request| matches!(request, NetworkSendRequest::Taunt { .. }))
                .collect()
        }
        match step {
            0 => {
                let country = {
                    let owners = host.owners();
                    let runtime = owners.match_state.sim_runtime.runtime().context("match")?;
                    let sim = &runtime.simulation;
                    let local = sim.session().current_house().context("local House")?;
                    let name = sim
                        .houses()
                        .get(&local)
                        .and_then(|house| house.country())
                        .map(|country| sim.interner().resolve(country).to_string())
                        .context("local country")?;
                    runtime
                        .resources
                        .rules
                        .country_index(&name)
                        .context("country index")?
                        .0
                };
                // Taunt_1 is F5 (116) in the install's KeyboardMD.ini.
                chat_key(host, KeyCode::F5, &Key::Named(NamedKey::F5), None);
                let sent = taunts(host);
                let byte = ((country as u8) << 4) | 1;
                ensure!(
                    sent == [NetworkSendRequest::Taunt {
                        recipients: vec![1],
                        byte
                    }],
                    "F5 sent {sent:?}"
                );
                let local = playing(host);
                ensure!(local != Some(false), "the local taunt is not playing");
                chat_key(host, KeyCode::F6, &Key::Named(NamedKey::F6), None);
                let refused = taunts(host);
                ensure!(refused.is_empty(), "the 5 s clock let {refused:?} through");
                self.route
                    .push(json!({"frame":frame,"action":"F5 taunt sent",
                    "byte":byte,"local_playing":local,"second_refused":true}));
                self.phase = LanPhase::Taunt(1);
            }
            1 => {
                {
                    let owners = host.owners_mut();
                    crate::app::input::taunt::receive(
                        owners.frontend.multiplayer_shell_runtime,
                        owners.match_state.session_mode(),
                        owners.match_state.sim_runtime,
                        owners.process_assets,
                        owners.audio,
                        0x82,
                    );
                }
                let received = playing(host);
                ensure!(received != Some(false), "the received taunt is not playing");
                super::super::skirmish::press_diplomacy_tab(host)?;
                self.route
                    .push(json!({"frame":frame,"action":"taunt received",
                    "byte":0x82,"playing":received}));
                self.phase = LanPhase::Taunt(2);
            }
            2 => {
                let rect = {
                    let owners = host.owners();
                    ensure!(
                        diplomacy_view_of(
                            &owners.frontend,
                            owners.maps,
                            &owners.match_state,
                            owners.shell_rules,
                            owners.strings,
                        )
                        .taunts
                            == Some(true),
                        "TauntsOn is not shown checked"
                    );
                    let rules = active_rules(
                        RulesSource::of(
                            owners.frontend.chrome.shell_route(),
                            owners.frontend.chrome.screen(),
                        ),
                        owners.shell_rules,
                        owners.match_state.sim_runtime.rules(),
                    );
                    let layout = diplomacy::layout(
                        owners.platform,
                        owners.renderer,
                        owners.frontend.chrome.screen(),
                        owners.match_state.sim_runtime,
                        owners.match_state.match_presentation,
                        owners.match_state.menus,
                        rules,
                        owners.settings,
                    )
                    .context("0x73 has no hit geometry")?;
                    layout.control_rect(DiplomacyControl::Taunts)
                };
                // A press on the caption is outside the 18x18 icon.
                click_in_game(host, RectPx::new(rect.x + 40, rect.y, rect.w - 40, rect.h));
                {
                    let owners = host.owners();
                    ensure!(
                        diplomacy_view_of(
                            &owners.frontend,
                            owners.maps,
                            &owners.match_state,
                            owners.shell_rules,
                            owners.strings,
                        )
                        .taunts
                            == Some(true),
                        "a caption press toggled TauntsOn"
                    );
                }
                let point = click_in_game(
                    host,
                    crate::ui::skirmish_shell::checkbox_icon_rect(
                        rect,
                        crate::ui::shell::geom::RETAIL_SCALE,
                    ),
                );
                {
                    let owners = host.owners();
                    ensure!(
                        diplomacy_view_of(
                            &owners.frontend,
                            owners.maps,
                            &owners.match_state,
                            owners.shell_rules,
                            owners.strings,
                        )
                        .taunts
                            == Some(false),
                        "the TauntsOn icon press left it checked"
                    );
                }
                {
                    let owners = host.owners_mut();
                    if let Some(sfx) = owners.audio.sfx_player.as_mut() {
                        sfx.stop_all();
                    }
                    crate::app::input::taunt::receive(
                        owners.frontend.multiplayer_shell_runtime,
                        owners.match_state.session_mode(),
                        owners.match_state.sim_runtime,
                        owners.process_assets,
                        owners.audio,
                        0x83,
                    );
                }
                ensure!(
                    playing(host) != Some(true),
                    "a taunt played with TauntsOn cleared"
                );
                // A send past the 5 s clock is refused by the player's own
                // TauntsOn.
                {
                    let owners = host.owners_mut();
                    let mode = owners.match_state.session_mode();
                    crate::app::input::taunt::execute(
                        owners.frontend.multiplayer_shell_runtime,
                        mode,
                        owners.match_state.session,
                        owners.match_state.sim_runtime,
                        owners.match_state.messages.chat(),
                        owners.process_assets,
                        owners.audio,
                        2,
                        crate::app::match_runtime::frame_pacer::wall_clock_ms() + 60_000,
                    );
                }
                let blocked = taunts(host);
                ensure!(blocked.is_empty(), "TauntsOn off sent {blocked:?}");
                self.route.push(
                    json!({"frame":frame,"action":"TauntsOn cleared","caption_press_ignored":true,"send_refused":true,
                    "point":point,"received_refused":true}),
                );
                self.phase = LanPhase::Settle(2);
            }
            _ => {}
        }
        Ok(())
    }
}
