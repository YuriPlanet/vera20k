//! BC/BD and C2/C9 commands after the shared window/control input owner
//! admits them.

mod start;
use super::*;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::session::{NetworkRowKind, PeerChoicesChange};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::strings::Strings;
use crate::skirmish_launch::{AiDifficulty, LaunchCountry, LaunchStartPosition, LaunchTeam};
use crate::ui::multiplayer_setup::*;
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;
use anyhow::Context;
pub(crate) use start::begin_external_lan_go;
pub(super) use start::request_campaign_start;

/// While C2's StartGame request is pending (`00B77E28`), its proc skips
/// checkboxes and sliders (`0x78F823`), and Back, ChooseMap and every
/// row combo test the same flag (`0x790C5B`, `0x791033`, `0x791075`,
/// `0x791097`, `0x790D12`). VERA's online host holds the same edits, and its
/// room's own, from its Start click while the guests accept the final
/// settings. It may still leave then, or `kick` a guest from its Player list:
/// either cancels that start, so a stalled guest need not hold the room to
/// the start's deadline.
fn held_while_starting(phase: StartPhase, action: &SetupAction, kick: bool) -> bool {
    match action {
        SetupAction::Back => phase.submitted(),
        SetupAction::Select { .. } if kick => phase.submitted(),
        SetupAction::ChooseMap
        | SetupAction::Select { .. }
        | SetupAction::Toggle { .. }
        | SetupAction::Trackbar { .. }
        | SetupAction::Join { .. }
        | SetupAction::DropRow { .. }
        | SetupAction::Lobby => phase.in_progress(),
        _ => false,
    }
}

/// The host's Player list puts Open, Closed, Open Observer or an AI on a
/// guest's row, which kicks the guest (`select`).
fn kicks_guest(
    renderer: &RendererState,
    frontend: &FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    action: &SetupAction,
) -> bool {
    let SetupAction::Select { control, value } = *action else {
        return false;
    };
    // 0 keeps the guest; the other two move it.
    !matches!(value, 0 | MOVE_TO_SPECTATORS | GIVE_SEAT)
        && matches!(SetupColumn::decode(control), Some((SetupColumn::Player, _)))
        && super::view(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules,
            process_assets,
            strings,
        )
        .and_then(|view| view.combo(control).map(|combo| combo.row))
        .is_some_and(|row| guest_on_row(&match_state.session, row).is_some())
}

/// The guest, not the host itself, on a host's row, with its team.
fn guest_on_row(session: &MatchSession, row: u8) -> Option<(usize, LaunchTeam)> {
    let launch = session.network_setup().filter(|_| session.host())?;
    launch
        .humans
        .iter()
        .enumerate()
        .find(|(index, human)| {
            *index != launch.local_player_index && human.raw_slot_index == Some(row)
        })
        .map(|(index, human)| (index, human.slot.team))
}

pub(crate) fn apply_action(state: &mut AppState, action: SetupAction) {
    let dialog = super::dialog(&state.frontend, &state.shell_layout, &state.match_state);
    let phase = super::start_phase(state.frontend.network_setup_protocol.as_ref());
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let kick = phase.in_progress()
        && kicks_guest(
            &state.renderer,
            &state.frontend,
            &state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
            &action,
        );
    if held_while_starting(phase, &action, kick) {
        return;
    }
    let refusal_notice = refused_action_notice(
        &action,
        state.match_state.session.host(),
        state
            .frontend
            .network_setup_protocol
            .as_ref()
            .is_some_and(|protocol| !protocol.locked),
    );
    let result = match action {
        SetupAction::Start => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            start::request_start(
                state.config.game_config(),
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
            )
        }
        SetupAction::Accept => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            accept(
                &state.renderer,
                &mut state.frontend,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
            )
        }
        SetupAction::Back => {
            if state
                .frontend
                .network_setup_protocol
                .as_ref()
                .is_some_and(|protocol| !protocol.locked)
            {
                if !dialog.wol() && state.match_state.lan_service.is_some() {
                    //5E09CD..5E0AC6 services the direct Type10 drain before
                    // leaving. The visit owner bounds VERA's larger FIFO;
                    // its completion resumes this ordinary Back transition.
                    if let Err(error) = crate::app::lan_service::begin_setup_back(
                        state.match_state.lan_service.as_mut(),
                        &state.match_state.session,
                    ) {
                        log::error!("LAN setup departure failed: {error:#}");
                    } else {
                        // LAN host Back (BC WndProc 005DE520, original 5DE733..5DE742)
                        // calls Snapshot 5ED400 before publishing result 2. Preserve
                        // that same profile before VERA's asynchronous departure lock
                        // makes teardown read-only.
                        if state
                            .frontend
                            .network_setup_protocol
                            .as_ref()
                            .is_some_and(|protocol| protocol.editable())
                        {
                            super::remember_setup(
                                &mut state.frontend,
                                &state.shell_layout,
                                &state.maps,
                                &mut state.match_state,
                            );
                        }
                        super::lock_lan_departure(&mut state.frontend.network_setup_protocol);
                    }
                } else {
                    // WOL C2 Back's leave (0x7900B8) goes to the lobby's
                    // service once C2 has closed (commit_back).
                    if !(dialog.wol() && dialog.host) {
                        queue(
                            &mut state.frontend.network_setup_protocol,
                            NetworkSetupRequest::Leave,
                        );
                    }
                    // C9 Back (0x791E4A..5F) closes only when the leave call
                    // fails; otherwise the channel-left event closes it.
                    if !(dialog.wol() && !dialog.host) {
                        App::leave_shell_dialog(
                            state,
                            crate::app::frontend::shell_transition::ShellSlideKind::NetworkSetup(
                                dialog,
                            ),
                            crate::app::shell_network_setup::commit_back,
                        );
                    }
                }
            }
            Ok(())
        }
        SetupAction::ChooseMap => {
            if state.match_state.session.campaign_room().is_none()
                && state.match_state.session.host()
                && state
                    .frontend
                    .network_setup_protocol
                    .as_ref()
                    .is_some_and(|protocol| !protocol.locked)
            {
                App::leave_shell_dialog(
                    state,
                    crate::app::frontend::shell_transition::ShellSlideKind::NetworkSetup(dialog),
                    |state| {
                        crate::app::shell_network_setup::open_choose_map(
                            &state.config,
                            &state.renderer,
                            &mut state.frontend,
                            &mut state.dialogs,
                            &mut state.maps,
                            &state.match_state,
                            &mut state.process_assets,
                            &state.strings,
                        )
                    },
                );
            }
            Ok(())
        }
        SetupAction::Toggle { control } => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            toggle(
                &state.renderer,
                &mut state.frontend,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                control,
            )
        }
        SetupAction::Trackbar { control, value } => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            trackbar(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                control,
                value,
            )
        }
        SetupAction::Select { control, value } => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            select(
                state.config.game_config(),
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                control,
                value,
            )
        }
        SetupAction::Join { control } => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            join(
                &state.renderer,
                &mut state.frontend,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                control,
            )
        }
        SetupAction::DropRow { row, group } => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            drop_row(
                &state.renderer,
                &mut state.frontend,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                row,
                group,
            )
        }
        SetupAction::Chat(text) if dialog.wol() => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            super::wol::chat(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                text,
            );
            Ok(())
        }
        SetupAction::Emote => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            super::wol::emote(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
            );
            Ok(())
        }
        // 0x00790C8D (C2) and 0x0079235F (C9): the modal page dialog 0xCF.
        SetupAction::RosterPage { forward } => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            if let Some(view) = super::view(
                &state.renderer,
                &state.frontend,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
            ) && !view.locked
                && let Some(ui) = state.frontend.multiplayer_setup.as_mut()
            {
                ui.page_rows(&view.pages, forward);
                crate::app::input::multiplayer_setup::drop_pointer(
                    &state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state,
                    true,
                );
            }
            Ok(())
        }
        SetupAction::GameOptions(open) => {
            crate::app::input::multiplayer_setup::drop_pointer(
                &state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state,
                true,
            );
            if let Some(ui) = state.frontend.multiplayer_setup.as_mut() {
                ui.show_game_options(open);
            }
            Ok(())
        }
        SetupAction::Lobby => {
            crate::app::shell_wol::lobby::visit_lobby(&mut state.frontend);
            Ok(())
        }
        SetupAction::MapOffer { download } => {
            crate::app::input::multiplayer_setup::drop_pointer(
                &state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.match_state,
                false,
            );
            let Some(ui) = state.frontend.multiplayer_setup.as_mut() else {
                return;
            };
            if download {
                if let Some(offer) = ui.map_offer.as_mut() {
                    offer.downloading = true;
                }
            } else {
                // Without the map the player cannot play here.
                ui.map_offer = None;
                apply_action(state, SetupAction::Back);
            }
            Ok(())
        }
        SetupAction::Page => {
            crate::app::shell_wol::page::open_page_dialog(
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.platform,
                &mut state.match_state,
                &state.strings,
                &state.renderer,
                None,
            );
            Ok(())
        }
        SetupAction::Chat(text) => {
            // Original BC/BD chat is admitted even during its GO input lock.
            let name = state
                .match_state
                .session
                .local_player_name()
                .unwrap_or_default()
                .to_owned();
            let display = format!("[{name}] {}", String::from_utf16_lossy(&text));
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::shell_lan::append_room_chat(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                crate::ui::lan_shell::LanChatLine {
                    text: display.encode_utf16().collect(),
                    color: 0x40ffff,
                },
            );
            queue(
                &mut state.frontend.network_setup_protocol,
                NetworkSetupRequest::Chat(text),
            );
            Ok(())
        }
    };
    if let Err(error) = result {
        log::warn!("network setup command refused: {error:#}");
        if let Some(key) = refusal_notice {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            super::room_notice(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &crate::i18n::tr(key),
            );
        }
    }
}

fn refused_action_notice(
    action: &SetupAction,
    host: bool,
    unlocked: bool,
) -> Option<&'static str> {
    (host && unlocked && matches!(action, SetupAction::Start)).then_some("VERA:StartRefusedSetup")
}

pub(super) fn queue(protocol: &mut Option<NetworkSetupProtocol>, request: NetworkSetupRequest) {
    if let Some(protocol) = protocol.as_mut() {
        protocol.requests.push(request);
    }
}

fn toggle(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    anyhow::ensure!(current.enabled(control), "disabled checkbox");
    let mut options = match_state
        .session
        .network_setup()
        .expect("view has setup")
        .options
        .clone();
    match control {
        0x54E => {
            crate::skirmish_launch::click_short_game(&mut options.short_game, &mut options.bases)
        }
        BASES => crate::skirmish_launch::click_bases(&mut options.bases, &mut options.short_game),
        // C2's other hidden session checkboxes: Multi-Engineer (0x78FB2B),
        // Harvester Truce (0x78FBBB) and Fog of War (0x78FC07).
        MULTI_ENGINEER => options.multi_engineer = !options.multi_engineer,
        HARVESTER_TRUCE => options.harvester_truce = !options.harvester_truce,
        // VERA's own, under Harvester Truce.
        NO_HARVESTER_AUTO_ATTACK => {
            options.no_harvester_auto_attack = !options.no_harvester_auto_attack
        }
        FOG_OF_WAR => options.fog_of_war = !options.fog_of_war,
        0x3E8 => options.mcv_redeploy = !options.mcv_redeploy,
        0x54D => options.crates = !options.crates,
        0x69A => options.super_weapons = !options.super_weapons,
        0x69D => options.build_off_ally = !options.build_off_ally,
        // VERA's room adds these in its Game Options.
        BRIDGES => options.bridges_destroyable = !options.bridges_destroyable,
        ALLYING => options.ally_change_allowed = !options.ally_change_allowed,
        NO_YURI => options.bans.yuri = !options.bans.yuri,
        NO_FRANCE => options.bans.france = !options.bans.france,
        NO_SPY => options.bans.spy = !options.bans.spy,
        NO_STOLEN_TECH => options.bans.stolen_tech = !options.bans.stolen_tech,
        TERRAIN_DEFORMATION => {
            let rules = &mut options.host_rules;
            rules.terrain_deformation = !rules.terrain_deformation;
        }
        BUILDING_QUEUE => {
            let rules = &mut options.host_rules;
            rules.building_production_queue = !rules.building_production_queue;
        }
        crate::ui::multiplayer_setup::FIX_ORIGINAL_BUGS => {
            let rules = &mut options.host_rules;
            rules.fix_original_bugs = !rules.fix_original_bugs;
        }
        _ => anyhow::bail!("unknown setup checkbox"),
    }
    match_state.session.set_network_options(options)?;
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    super::bans::clear_banned_rows(&mut match_state.session, rules)?;
    host_option_edited(frontend, shell_layout, match_state)?;
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::PublishOptions,
    );
    Ok(())
}

/// C2 checkbox and slider handlers (`0x78F9C1`, `0x78FA97`) clear every
/// remote acceptance at once (`005E9850`); BC leaves that to peers' A0.
pub(super) fn host_option_edited(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
) -> anyhow::Result<()> {
    if super::dialog(frontend, shell_layout, match_state).wol() {
        super::wol::clear_guest_acceptance(
            &mut frontend.network_setup_protocol,
            &mut match_state.session,
        )?;
    }
    Ok(())
}

fn trackbar(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
    value: i32,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    anyhow::ensure!(current.enabled(control), "disabled slider");
    let range = current
        .trackbars
        .iter()
        .find(|bar| bar.id == control)
        .ok_or_else(|| anyhow::anyhow!("unknown setup slider"))?
        .range;
    let value = range.stepped(range.set_up(value));
    if control == DIFFICULTY && match_state.session.campaign_room().is_some() {
        return super::campaign_room::set_difficulty(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            value,
        );
    }
    if control == DIFFICULTY {
        frontend
            .multiplayer_shell_runtime
            .set_cooperative_difficulty(value);
    } else if control == TEAM_COUNT {
        // 1 is Off.
        let teams = u8::try_from(value).ok().filter(|teams| *teams >= 2);
        if match_state
            .session
            .network_setup()
            .is_some_and(|launch| launch.options.teams == teams)
        {
            return Ok(());
        }
        return super::teams::set_teams(
            &mut frontend.network_setup_protocol,
            &mut match_state.session,
            teams,
        )
        .and_then(|()| host_option_edited(frontend, shell_layout, match_state));
    } else if control == ROOM_SIZE {
        // The room's Max players, which the online lobby lists; the next
        // Create Game starts from it.
        let people = u8::try_from(value).unwrap_or(u8::MAX);
        let session = &mut match_state.session;
        if session.network_people_limit() == Some(people) {
            return Ok(());
        }
        session.set_network_people_limit(people)?;
        frontend
            .room_prefs
            .set_room_players(session.network_people_limit().unwrap_or(people));
        if super::dialog(frontend, shell_layout, match_state).wol() {
            queue(
                &mut frontend.network_setup_protocol,
                NetworkSetupRequest::Advertise,
            );
        }
        return Ok(());
    } else {
        let mut options = match_state
            .session
            .network_setup()
            .expect("view has setup")
            .options
            .clone();
        let before = options.clone();
        match control {
            SPEED => {
                options.game_speed =
                    crate::ui::shell::game_speed::SpeedContext::Network.stored_speed(value)
            }
            CREDITS => {
                let credits = frontend
                    .skirmish_shell_state
                    .trackbar_bounds()
                    .credits_from_visual_position(value);
                if options.starting_credits == credits {
                    return Ok(());
                }
                options.starting_credits = credits;
            }
            UNITS => options.unit_count = value,
            // 1 is Off.
            SUPERWEAPON_LIMIT => {
                let limit = crate::rules::personal_rules::admitted_superweapon_limit(value);
                if options.host_rules.superweapon_limit == limit {
                    return Ok(());
                }
                options.host_rules.superweapon_limit = limit;
            }
            TECH_LEVEL => options.tech_level = value,
            _ => anyhow::bail!("unknown setup slider"),
        }
        // A drag sends only when its value moves.
        if options == before {
            return Ok(());
        }
        match_state.session.set_network_options(options)?;
    }
    host_option_edited(frontend, shell_layout, match_state)?;
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::PublishOptions,
    );
    Ok(())
}

fn select(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    control: u16,
    value: i32,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    let combo = current
        .combo(control)
        .filter(|combo| combo.visible && combo.enabled && !current.locked)
        .ok_or_else(|| anyhow::anyhow!("disabled setup combo"))?;
    anyhow::ensure!(
        combo.choices.iter().any(|choice| choice.value == value),
        "selection no longer belongs to this popup"
    );
    let room_role = match_state.session.campaign_room().is_some()
        && matches!(
            SetupColumn::decode(control),
            Some((SetupColumn::Country, _))
        );
    if matches!(control, CAMPAIGN_SERIES | CAMPAIGN_STAGE) || room_role {
        return super::campaign_room::select(
            game_config,
            renderer,
            frontend,
            dialogs,
            shell_layout,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            control,
            combo.row,
            value,
        );
    }
    // The team bar's lists: the caption and a grey item do nothing.
    if matches!(control, TEAM_MENU | SEAT_MENU) {
        if combo
            .choices
            .iter()
            .any(|choice| choice.value == value && !choice.greyed)
        {
            return super::team_menus::select(
                game_config,
                frontend,
                shell_layout,
                maps,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                control,
                value,
            );
        }
        return Ok(());
    }
    if let Some(page_row) = team_add_ai_row(control) {
        let group = current.headers[page_row]
            .as_ref()
            .map(|header| header.group);
        return add_ai(frontend, shell_layout, match_state, group, combo.row, value);
    }
    let (column, _) =
        SetupColumn::decode(control).ok_or_else(|| anyhow::anyhow!("unknown setup combo"))?;
    let row = usize::from(combo.row);
    // VERA's host moves a guest as the guest's own choices would: into a
    // seat or to the spectators from its Player list; its side, colour,
    // start and team from the rest of its row, below.
    let guest = guest_on_row(&match_state.session, combo.row);
    if let Some((index, team)) = guest {
        let observer = match value {
            MOVE_TO_SPECTATORS => Some(true),
            GIVE_SEAT => Some(false),
            _ => None,
        };
        if let Some(observer) = observer.filter(|_| column == SetupColumn::Player) {
            let change = super::service::move_player(
                frontend,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                index,
                team,
                observer,
            )?;
            super::service::publish_choices(frontend, shell_layout, match_state, change);
            return Ok(());
        }
    }
    if column == SetupColumn::Player {
        // 0x5EC9F0 returns at once when the row keeps its item.
        if value == 0 || combo.selected.map(|index| combo.choices[index].value) == Some(value) {
            return Ok(());
        }
        let kind = match value {
            2 => NetworkRowKind::Open,
            3 => NetworkRowKind::Closed,
            4 => NetworkRowKind::Ai(AiDifficulty::Easy),
            5 => NetworkRowKind::Ai(AiDifficulty::Normal),
            6 => NetworkRowKind::Ai(AiDifficulty::Hard),
            7 => NetworkRowKind::OpenObserver,
            _ => anyhow::bail!("unknown setup row type"),
        };
        if let Some(peer) = match_state
            .session
            .choose_network_row_kind(row as u8, kind)?
        {
            let keep_out = match_state.session.network_several_observers();
            queue(
                &mut frontend.network_setup_protocol,
                NetworkSetupRequest::Kick {
                    name: peer.name,
                    keep_out,
                },
            );
        }
        // Then online ([0xAC116C]) the advertisement 0x78F000: the game
        // record and user limit count Open Observer rows.
        if super::dialog(frontend, shell_layout, match_state).wol() {
            queue(
                &mut frontend.network_setup_protocol,
                NetworkSetupRequest::Advertise,
            );
        }
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::PublishOptions,
        );
        //5EC9F0 ->5DAF30 publishes the changed row bindings independently
        //of the options' participant array, including kicked/unbound nodes.
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::PublishRoster,
        );
        return Ok(());
    }
    let mut slot = match_state
        .session
        .network_row_choices(row as u8)
        .ok_or_else(|| anyhow::anyhow!("setup row has no choices"))?;
    match column {
        // Observer (-3) asks to watch and keeps the side.
        SetupColumn::Country if value == -3 => {}
        SetupColumn::Country => {
            slot.country_random = value == -2;
            if value >= 0 {
                slot.country = LaunchCountry::from_country_index(value as u32);
            }
        }
        SetupColumn::Color => {
            slot.color_random = value == -2;
            if value >= 0 {
                slot.color_index = value as u8;
            }
        }
        SetupColumn::Start => {
            slot.start_position = LaunchStartPosition::from_shell_value(value)
                .ok_or_else(|| anyhow::anyhow!("start outside the shell's start domain"))?
        }
        SetupColumn::Team => {
            slot.team = LaunchTeam::from_shell_value(value)
                .ok_or_else(|| anyhow::anyhow!("team outside the shell's team domain"))?
        }
        SetupColumn::Player => unreachable!(),
    }
    // A VERA room's guest watches with Observer and plays with a side; the
    // host edits only a seated guest's row.
    let observer = if column == SetupColumn::Country {
        value == -3
    } else if guest.is_some() {
        false
    } else {
        match_state
            .session
            .network_setup()
            .expect("view has setup")
            .local_player()
            .is_observer()
    };
    if let Some((index, _)) = guest {
        let change = super::service::place_player(
            frontend,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            index,
            slot,
            observer,
        )?;
        super::service::publish_choices(frontend, shell_layout, match_state, change);
        return Ok(());
    }
    commit_row(
        frontend,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        row as u8,
        slot,
        observer,
    )
}

/// Writes the choices of a row this player edits, then sends them: a
/// guest's own to the host, which answers with its options; the host's in
/// its options.
fn commit_row(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    row: u8,
    slot: crate::skirmish_launch::SkirmishLocalSlot,
    observer: bool,
) -> anyhow::Result<()> {
    match_state
        .session
        .set_network_row_choices(row, slot.clone())?;
    let launch = match_state.session.network_setup().expect("editable setup");
    if launch.local_player().raw_slot_index == Some(row) {
        frontend
            .multiplayer_shell_runtime
            .update_local_preferences(launch.local_player(), launch.mode.id);
    }
    if match_state.session.host() {
        // The host's own Watch, or Join from the spectators.
        if launch.local_player().is_observer() != observer {
            let index = launch.local_player_index;
            let change = super::service::place_player(
                frontend,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                index,
                slot,
                observer,
            )?;
            super::service::publish_choices(frontend, shell_layout, match_state, change);
            return Ok(());
        }
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::PublishOptions,
        );
        return Ok(());
    }
    if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
        // The host's answer may put the guest here (`service::tell_moved`).
        protocol.asked_place = Some((slot.team, observer));
        protocol.requests.push(NetworkSetupRequest::PlayerChoices {
            row,
            slot,
            observer,
        });
    }
    Ok(())
}

/// VERA's header Join: the player moves to the header's team as its Team
/// list does, a spectator into a free seat on it as a side in its Side list
/// does; the spectators' Watch asks to watch as Observer there does.
fn join(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    control: u16,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    anyhow::ensure!(current.enabled(control), "Join is not offered");
    let group = current
        .header_button(control)
        .ok_or_else(|| anyhow::anyhow!("no header Join"))?
        .group;
    let local = match_state
        .session
        .network_setup()
        .expect("view has setup")
        .local_player();
    let row = local
        .raw_slot_index
        .ok_or_else(|| anyhow::anyhow!("the local player has no row"))?;
    let mut slot = local.slot.clone();
    let observer = match group {
        SetupGroup::Team(team) => {
            slot.team = LaunchTeam::Team(team);
            false
        }
        SetupGroup::Players => {
            slot.team = match_state.session.network_default_team();
            false
        }
        SetupGroup::NoTeam => anyhow::bail!("no team has no Join"),
        SetupGroup::ClosedSeats => anyhow::bail!("closed seats have no Join"),
        SetupGroup::Spectators => true,
    };
    commit_row(
        frontend,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        row,
        slot,
        observer,
    )
}

/// The host drops a dragged roster row on another box ([`put_on_team`]).
fn drop_row(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    row: u8,
    group: SetupGroup,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    let page_row = current
        .headers
        .iter()
        .position(|header| header.as_ref().is_some_and(|header| header.group == group));
    anyhow::ensure!(
        page_row.is_some_and(|header| current.drop_group(row, header) == Some(group)),
        "the row does not drop there"
    );
    let session = &match_state.session;
    let team = match group {
        SetupGroup::Team(team) => LaunchTeam::Team(team),
        SetupGroup::Players => session.network_default_team(),
        _ => LaunchTeam::None,
    };
    let observer = group == SetupGroup::Spectators;
    let change = put_on_team(
        frontend,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        row,
        team,
        observer,
    )?;
    super::service::publish_choices(frontend, shell_layout, match_state, change);
    Ok(())
}

/// The host puts roster row `row` on `team`, or to watch keeping its team:
/// a person as the host's Team list or Seat and Move to spectators would
/// move them (`service::move_player`), an AI as its Team list would. The
/// caller publishes the change.
pub(super) fn put_on_team(
    frontend: &FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    row: u8,
    team: LaunchTeam,
    observer: bool,
) -> anyhow::Result<PeerChoicesChange> {
    let session = &match_state.session;
    let launch = session.network_setup().context("no setup")?;
    if let Some(index) = launch
        .humans
        .iter()
        .position(|human| human.raw_slot_index == Some(row))
    {
        let team = if observer {
            launch.humans[index].slot.team
        } else {
            team
        };
        return super::service::move_player(
            frontend,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            index,
            team,
            observer,
        );
    }
    let mut slot = session
        .network_row_choices(row)
        .ok_or_else(|| anyhow::anyhow!("the AI's row has no choices"))?;
    slot.team = team;
    match_state.session.set_network_row_choices(row, slot)?;
    Ok(PeerChoicesChange {
        roster: false,
        options: true,
    })
}

/// The host's Add AI on a box header: an AI of the picked difficulty in
/// the list's row, the room's AI seat
/// (`MatchSession::network_ai_seat`), on the
/// header's team (with Teams Off, the mode's default). It publishes as the
/// Player list's AI does.
fn add_ai(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    group: Option<SetupGroup>,
    row: u8,
    value: i32,
) -> anyhow::Result<()> {
    let team = match group {
        Some(SetupGroup::Team(team)) => LaunchTeam::Team(team),
        Some(SetupGroup::Players) => match_state.session.network_default_team(),
        _ => anyhow::bail!("Add AI belongs to a box header"),
    };
    let difficulty = match value {
        0 => return Ok(()),
        4 => AiDifficulty::Easy,
        5 => AiDifficulty::Normal,
        6 => AiDifficulty::Hard,
        _ => anyhow::bail!("unknown AI difficulty"),
    };
    anyhow::ensure!(
        match_state.session.network_ai_seat() == Some(row),
        "Add AI's seat is no longer free"
    );
    match_state
        .session
        .choose_network_row_kind(row, NetworkRowKind::Ai(difficulty))?;
    let mut slot = match_state
        .session
        .network_row_choices(row)
        .ok_or_else(|| anyhow::anyhow!("the AI's row has no choices"))?;
    slot.team = team;
    match_state.session.set_network_row_choices(row, slot)?;
    if super::dialog(frontend, shell_layout, match_state).wol() {
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::Advertise,
        );
    }
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::PublishOptions,
    );
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::PublishRoster,
    );
    Ok(())
}

pub(super) fn accept(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
) -> anyhow::Result<()> {
    let current = super::view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets,
        strings,
    )
    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
    anyhow::ensure!(current.enabled(ACCEPT), "Accept is not eligible");
    let index = match_state
        .session
        .network_setup()
        .expect("view has setup")
        .local_player_index;
    match_state.session.set_network_player_ready(index, true)?;
    if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
        protocol.start_requested = false;
    }
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::Ready(true),
    );
    Ok(())
}

pub(crate) fn commit_start(state: &mut AppState, agreed_seed: u32) {
    if let Err(error) = try_commit_start(state, agreed_seed) {
        log::error!("Could not start the network match: {error:#}");
        if state.external_launch.is_external() {
            App::fail_external_launch(state, &crate::i18n::tr("VERA:StartRefusedSetup"));
        } else if super::quick_match(state.frontend.network_setup_protocol.as_ref()) {
            crate::app::shell_wol::start_aborted(state);
        } else {
            super::commit_back(state);
        }
    }
}

fn validate_commit_countries(
    session: &crate::app::match_runtime::session::MatchSession,
    process_assets: &mut ProcessAssets,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    skirmish: &mut crate::ui::skirmish_shell::SkirmishShellState,
    multiplayer: &mut crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    is_campaign: bool,
) -> anyhow::Result<()> {
    // Always flush any pending room-INI install or clear before validating or
    // persisting preferences: no-op when `room_countries_changed` is false.
    process_assets.refresh_room_countries(true, shell_rules, skirmish, multiplayer);
    if !is_campaign
        && let Some(launch) = session.network_setup()
    {
        multiplayer
            .validate_network_countries(launch)
            .context("network country identity")?;
    }
    Ok(())
}

/// The lobby's watch admission and playable starts freeze the same world.
/// Each caller owns the return from a refusal.
pub(super) fn try_commit_start(state: &mut AppState, agreed_seed: u32) -> anyhow::Result<()> {
    let campaign = super::campaign_room::prepared_start(
        state.config.game_config(),
        &state.match_state.session,
        &state.process_assets,
    )?;
    validate_commit_countries(
        &state.match_state.session,
        &mut state.process_assets,
        &mut state.shell_rules,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.multiplayer_shell_runtime,
        campaign.is_some(),
    )?;
    if !super::quick_match(state.frontend.network_setup_protocol.as_ref())
        && !super::external(state.frontend.network_setup_protocol.as_ref())
    {
        super::persist_setup_preferences(
            &mut state.frontend,
            &state.shell_layout,
            &state.match_state,
        );
    }
    // The host's random map keeps the start staging its generator wrote
    // (Scenario +0x1140, 0x0059647B..0x00596565), as skirmish's does. A
    // guest's comes from the host's last 'W' (Scenario +0x11C0); without
    // one it has none, and the load is refused.
    // RESIDUAL: a native guest without a 'W' assigns starts from whatever
    // Scenario +0x11C0 last held.
    let selected = state
        .match_state
        .session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.clone());
    let (accepted_random_map, mut guest_staging) = if campaign.is_some() {
        (None, None)
    } else if state.match_state.session.host() {
        (
            state
                .frontend
                .skirmish_aux.random_map_retention_mut()
                .take_acceptance_for_loading(selected.as_deref()),
            None,
        )
    } else {
        (
            None,
            crate::app::shell_random_map::AcceptedRmgStartStaging::from_retained_staging(
                &state.frontend.multiplayer_shell_runtime.start_staging(),
                selected.as_deref(),
            ),
        )
    };
    if campaign.is_none()
        && accepted_random_map.is_none()
        && guest_staging.is_none()
        && matches!(
            state.match_state.session_mode(),
            SessionMode::Lan | SessionMode::Wol
        )
        && selected.as_deref().is_some_and(|file| {
            file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
        })
    {
        // A network rematch reuses the accepted W table after the first match
        // consumed its presentation preview. Full_Init6873E6 copies these
        // same Scenario+11C0 cells; it does not require regenerating a preview.
        let staging = state.frontend.multiplayer_shell_runtime.start_staging();
        guest_staging = Some(
            crate::app::shell_random_map::AcceptedRmgStartStaging::from_scenario_staging(&staging),
        );
    }
    // VERA's LAN room comes back after the match; the original one does not.
    use crate::app::match_runtime::session::NetworkRoomReturn;
    let dialog = super::dialog(&state.frontend, &state.shell_layout, &state.match_state);
    let room_return =
        if !dialog.modern || super::external(state.frontend.network_setup_protocol.as_ref()) {
            NetworkRoomReturn::Lobby
        } else if dialog.wol() {
            if super::quick_match(state.frontend.network_setup_protocol.as_ref()) {
                NetworkRoomReturn::Lobby
            } else {
                NetworkRoomReturn::Wol {
                    cooperative: None,
                    campaign: None,
                }
            }
        } else if dialog.host {
            NetworkRoomReturn::LanHost
        } else {
            crate::app::lan_service::admitted_host_room(state.match_state.lan_service.as_ref())
                .map(|(host, game_id)| NetworkRoomReturn::LanGuest {
                    host,
                    game_id,
                    until: None,
                })
                .unwrap_or_default()
        };
    let startup = state
        .match_state
        .session
        .freeze_network_start(agreed_seed, campaign)
        .context("network start")?;
    state
        .match_state
        .session
        .set_network_room_return(room_return);
    if state.match_state.session_mode() == crate::app::match_runtime::session::SessionMode::Wol {
        crate::app::shell_wol::match_started(&mut state.frontend);
    }
    state.frontend.multiplayer_setup.set(None);
    state.frontend.network_setup_protocol = None;
    state.shell_art.clear_map_preview();
    crate::app::loading::pump::begin_loading(
        state,
        crate::app::loading::pump::LoadingRequest::network(startup)
            .with_accepted_random_map(accepted_random_map)
            .with_start_staging(guest_staging),
    );
    Ok(())
}

pub(crate) fn open_choose_map(
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    maps: &mut Maps,
    match_state: &MatchState,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
) {
    // The shared chooser remains a transaction over the selected map. The
    // admitted setup is not edited until Use Map commits its result, and the
    // offline Skirmish dialog's retained selection is never touched.
    let Some(launch) = match_state.session.network_setup() else {
        return;
    };
    let mode_id = launch.mode.id;
    let record_index = launch.selected_map_file.as_deref().and_then(|file| {
        maps.catalog()
            .records()
            .iter()
            .position(|record| record.file_name.eq_ignore_ascii_case(file))
    });
    let setup_open = frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|p| !p.quick_match);
    crate::app::shell_skirmish::open_choose_map_modal(
        config,
        renderer,
        &frontend.chrome,
        &mut frontend.skirmish_shell_state,
        &mut frontend.multiplayer_shell_runtime,
        dialogs,
        maps,
        &match_state.session,
        match_state.session_mode(),
        setup_open,
        process_assets,
        strings,
        mode_id,
        record_index,
    );
}

/// Use Map commits the shared chooser transaction into the admitted session.
/// Cancel never calls this path and leaves every accepted choice untouched.
pub(crate) fn commit_map_selection(
    game_config: Option<&GameConfig>,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    mode_id: i32,
    map_index: usize,
    row: Option<usize>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        frontend
            .network_setup_protocol
            .as_ref()
            .is_some_and(|p| !p.locked),
        "setup is locked"
    );
    let mode = crate::skirmish_modes::mode_by_id(maps.modes(), mode_id)
        .ok_or_else(|| anyhow::anyhow!("unknown chosen game mode"))?;
    let map = maps
        .catalog()
        .shell_maps()
        .get(map_index)
        .ok_or_else(|| anyhow::anyhow!("unknown chosen map"))?;
    let file = map.file_name.clone();
    let metadata = super::local_map_metadata(game_config, maps.catalog(), process_assets, &file)?;
    let mode_changed = match_state
        .session
        .network_setup()
        .is_none_or(|launch| launch.mode.id != mode_id);
    let changed = match_state
        .session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.as_deref())
        .is_none_or(|current| !current.eq_ignore_ascii_case(&file))
        || match_state
            .session
            .network_map_metadata()
            .is_none_or(|current| current.display_name != metadata.display_name);
    // Use Map can reselect an already-uploaded source. Ask the same map
    // identity owner as received HostSetup before replacing its selection;
    // unchanged physical/effective bytes retain their image and marker bounds.
    let mut selected = match_state
        .session
        .network_setup()
        .ok_or_else(|| anyhow::anyhow!("no admitted setup"))?
        .clone();
    selected.mode = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(mode);
    selected.selected_map_file = Some(file.clone());
    let map_changed = match_state
        .session
        .network_map_requires_verification(&selected, &metadata)?;
    let removed =
        match_state
            .session
            .select_network_map(selected.mode, file.clone(), map.player_capacity)?;
    match_state
        .session
        .accept_network_map_metadata(metadata, None, true)?;
    for human in removed {
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::Kick {
                name: human.name,
                keep_out: false,
            },
        );
    }
    frontend.skirmish_aux.random_map_retention_mut().select_map(&file);
    frontend
        .multiplayer_shell_runtime
        .set_preferred_game_mode(mode_id);
    shell_art.clear_map_preview();
    if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
        protocol.invalidate_received_preview(map_changed);
    }
    if super::dialog(frontend, shell_layout, match_state).wol() {
        // C2 ChooseMap 0x790F68: acceptance clears only for a new
        // filename or title; the advertisement always follows (78F000).
        if changed {
            super::wol::clear_guest_acceptance(
                &mut frontend.network_setup_protocol,
                &mut match_state.session,
            )?;
        }
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::Advertise,
        );
    }
    // Use Map (`0x005E7160`) writes `[0xA8B254]` (0x005E7370), then runs
    // the mode's slots on LAN and WOL alike.
    super::note_scenario(frontend, maps, &match_state.session);
    super::cooperative::map_used(
        frontend,
        maps,
        &mut match_state.session,
        mode_changed,
        row.unwrap_or(0),
    )?;
    queue(
        &mut frontend.network_setup_protocol,
        NetworkSetupRequest::PublishOptions,
    );
    // A VERA room's spectators may move past the new players.
    if match_state.session.network_several_observers() {
        queue(
            &mut frontend.network_setup_protocol,
            NetworkSetupRequest::PublishRoster,
        );
    }
    Ok(())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    /// VERA's online host keeps its room still from its Start click, as C2
    /// does once StartGame is out, but may leave or kick a stalled guest
    /// while the guests accept.
    #[test]
    fn a_preparing_start_holds_the_hosts_edits_but_not_its_back_or_kick() {
        let edit = SetupAction::Select {
            control: 0,
            value: 0,
        };
        let drag = SetupAction::DropRow {
            row: 1,
            group: SetupGroup::Spectators,
        };
        let back = SetupAction::Back;
        assert!(held_while_starting(StartPhase::Preparing, &edit, false));
        assert!(held_while_starting(StartPhase::Preparing, &drag, false));
        assert!(!held_while_starting(StartPhase::Preparing, &back, false));
        assert!(!held_while_starting(StartPhase::Preparing, &edit, true));
        assert!(held_while_starting(StartPhase::Submitted, &back, false));
        assert!(held_while_starting(StartPhase::Submitted, &edit, true));
        assert!(!held_while_starting(StartPhase::Idle, &edit, false));
    }

    #[test]
    fn refused_start_action_posts_start_refused_notice_only_for_start() {
        assert_eq!(
            refused_action_notice(&SetupAction::Start, true, true),
            Some("VERA:StartRefusedSetup")
        );
        assert_eq!(refused_action_notice(&SetupAction::Start, false, true), None);
        assert_eq!(refused_action_notice(&SetupAction::Start, true, false), None);
        assert_eq!(refused_action_notice(&SetupAction::Accept, true, true), None);
        assert_eq!(refused_action_notice(&SetupAction::Back, true, true), None);
        assert_eq!(
            refused_action_notice(
                &SetupAction::Select {
                    control: 0,
                    value: 0,
                },
                true,
                true,
            ),
            None
        );
    }

    #[test]
    fn validate_commit_countries_flushes_pending_room_countries_before_validation() {
        use crate::app::frontend::skirmish_session::{
            MultiplayerShellRuntime, cooperative::CooperativeError, skirmish_global_defaults,
        };
        use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
        use crate::assets::asset_manager::{
            AssetManager, MediaArchiveMode, test_support::audio_test_install,
        };
        use crate::rules::room_inis::OfficialRuleset;
        use crate::skirmish_launch::{LaunchCountry, SkirmishLaunchSession};

        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tests/fixtures/lobby/official_ruleset.json",
        ))
        .unwrap();
        let official: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
        let downloaded = fixture["pack"].as_str().unwrap().as_bytes();
        let dir = audio_test_install("commit-country-flush");
        std::fs::write(
            dir.path().join("expandmd01.mix"),
            crate::map::source::test_support::make_new_format_mix_bytes(&[
                ("rulesmd.ini", b"[Countries]\n0=PersonalOnly\n"),
                ("artmd.ini", b"[TESTTANK]\nVoxel=no\n"),
                ("aimd.ini", b"[AI]\nValue=1\n"),
            ]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("VERA.INI"),
            "[MultiPlayer]\nSide=PersonalOnly\n",
        )
        .unwrap();
        let assets =
            AssetManager::with_mod(dir.path(), None, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let (startup_rules, _) = process.initialize_sources_if_needed(&assets).unwrap();
        let mut shell = crate::app::shell_rules::ShellRules::new(startup_rules);
        let mut skirmish = crate::ui::skirmish_shell::SkirmishShellState::default();
        let mut multiplayer = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            Some(dir.path()),
            None,
            shell.rules(),
            skirmish_global_defaults(&skirmish),
        );
        process.return_from_loading(assets);

        let launch_fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let mut setup: SkirmishLaunchSession =
            serde_json::from_value(launch_fixture["launch"].clone()).unwrap();
        setup.humans[0].slot.country = LaunchCountry::from_country_index(1);
        setup.mode.override_file = "MPBattleMD.ini".into();

        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::Wol);
        session
            .accept_network_setup(setup.clone(), false, None, false)
            .unwrap();
        session.select_official_ruleset(official.clone()).unwrap();
        let pack = official
            .verify_download(downloaded, "MPBattleMD.ini")
            .unwrap();
        session.accept_room_inis(std::sync::Arc::new(pack)).unwrap();
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());

        // Without an intervening poll, the guest still holds only its personal 1-country roster.
        assert!(matches!(
            multiplayer.validate_network_countries(session.network_setup().unwrap()),
            Err(CooperativeError::InvalidCountryIndex { index: 1, count: 1 })
        ));

        // No-slide commit flushes the verified 2-country room roster before validating.
        validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap();
        assert_eq!(
            process.multiplayer_countries().collect::<Vec<_>>(),
            [
                ("Americans", Some("First official")),
                ("French", Some("Second official")),
            ]
        );

        // Out-of-range indices are still rejected against the flushed room roster,
        // while campaign rooms skip country-index validation.
        let mut invalid = setup;
        invalid.humans[0].slot.country = LaunchCountry::from_country_index(2);
        session
            .accept_network_setup(invalid.clone(), false, None, false)
            .unwrap();
        let error = validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<CooperativeError>(),
            Some(CooperativeError::InvalidCountryIndex { index: 2, count: 2 })
        ));
        validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            true,
        )
        .unwrap();

        // Clearing room INIs back to the personal 1-country install on the same frame
        // must also flush before validation even when `session.room_inis()` is `None`.
        let mut personal_setup = invalid;
        personal_setup.humans[0].slot.country = LaunchCountry::from_country_index(1);
        session.leave_network();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(personal_setup, false, None, false)
            .unwrap();
        assert!(session.room_inis().is_none());
        assert!(process.sync_room_inis(session.room_ini_inputs()).unwrap());
        let restored_error = validate_commit_countries(
            &session,
            &mut process,
            &mut shell,
            &mut skirmish,
            &mut multiplayer,
            false,
        )
        .unwrap_err();
        assert!(matches!(
            restored_error.downcast_ref::<CooperativeError>(),
            Some(CooperativeError::InvalidCountryIndex { index: 1, count: 1 })
        ));
    }
}
