use super::tests::test_message_ctx;
use super::*;
use crate::app::match_runtime::session::{NetworkReturnContext, NetworkSendRequest};

fn with_room(
    mode: SessionMode,
    width: i32,
    run: impl FnOnce(&mut MessageCtx<'_>, &mut MatchSession),
) {
    let mut launch = crate::skirmish_launch::battle_session("CHAT.MAP", &[]);
    for (idx, name) in [(1, "Friend"), (2, "Rival")] {
        let mut guest = launch.local_player().clone();
        guest.raw_slot_index = Some(idx);
        guest.slot.color_index = idx;
        guest.name = name.into();
        launch.humans.push(guest);
    }
    let mut session = MatchSession::default();
    session.enter_network(if mode == SessionMode::Wol {
        NetworkReturnContext::Wol
    } else {
        NetworkReturnContext::LanLobby
    });
    session
        .accept_network_setup(launch, true, Some(7), false)
        .unwrap();
    session.set_network_start_seed(123).unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    session.freeze_network_start(123, None).unwrap();
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Countries]\n0=Americans\n[Americans]\nMultiplay=yes\n[AudioVisual]\nMessageDelay=1\n",
        ))
        .unwrap();
    let mut sim = crate::sim::world::Simulation::with_seed(1);
    let country = sim.intern("Americans");
    for (index, name) in ["Player", "Friend", "Rival"].into_iter().enumerate() {
        let owner = sim.intern(&session.network_source_owner(index).unwrap());
        let mut house =
            crate::sim::house_state::HouseState::new(owner, 0, Some(country), true, 0, 10);
        house.set_ui_name_for_test(crate::sim::house_state::HouseUiName::handle(name));
        sim.houses_mut_for_test().register(house);
        if index == 0 {
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
        }
    }
    sim.house_alliances_mut_for_test()
        .entry(
            session
                .network_source_owner(0)
                .unwrap()
                .to_ascii_uppercase(),
        )
        .or_default()
        .insert(
            session
                .network_source_owner(1)
                .unwrap()
                .to_ascii_uppercase(),
        );
    let mut runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(runtime));
    let glyphs: Vec<_> = (0x20u16..=0x7E)
        .map(|cp| (cp, if cp == u16::from(b'i') { 1 } else { 5 }))
        .collect();
    let font = crate::render::bit_font::tests::make_test_font(&glyphs, 5);
    let colors = crate::map::houses::HouseColorMap::default();
    let mut messages = MatchMessagesState::default();
    let mut ctx = test_message_ctx(&mut messages, &font, &host, &rules, &colors, width);
    ctx.messages.chat_mut().set_listens(2, false);
    run(&mut ctx, &mut session);
}

fn keys(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    strings: &Strings,
    mode: SessionMode,
    input: impl IntoIterator<Item = EditKey>,
    effects: &mut ChatEffects,
) {
    for key in input {
        apply_input(
            ctx,
            session,
            &mut BeaconManager::default(),
            &ImeState::default(),
            strings,
            mode,
            key,
            effects,
        );
    }
}

fn queued(session: &mut MatchSession) -> Vec<(Vec<usize>, String)> {
    session
        .take_network_send_requests()
        .into_iter()
        .map(|request| {
            let NetworkSendRequest::Chat { recipients, text } = request else {
                panic!("unexpected match request")
            };
            (recipients, text)
        })
        .collect()
}

fn type_line(
    ctx: &mut MessageCtx<'_>,
    session: &mut MatchSession,
    strings: &Strings,
    mode: SessionMode,
    target: ChatTarget,
    text: &str,
) -> ChatEffects {
    let mut effects = ChatEffects::default();
    assert!(open_edit(ctx, session, strings, target, &mut effects));
    keys(
        ctx,
        session,
        strings,
        mode,
        text.encode_utf16()
            .map(EditKey::Unit)
            .chain([EditKey::Enter]),
        &mut effects,
    );
    assert!(!ctx.messages.editing());
    assert_eq!(ctx.messages.chat().target, ChatTarget::None);
    effects
}

#[test]
fn online_commands_never_enter_the_match_send_queue_or_local_echo() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(Some(crate::assets::csf_file::test_csf(&[
            ("TXT_FROM", "%s: "),
            ("TXT_PAGE_COMMAND", "/私聊"),
            ("TXT_REPLY_COMMAND", "/ответ"),
            ("TXT_REPLY_COMMAND_SHORT", "/回"),
            ("TXT_ONLINE_COMMAND", "/在线"),
        ])));
        for width in [1200, 158, 36] {
            with_room(mode, width, |ctx, session| {
                for (target, peers) in [
                    (ChatTarget::All, vec![1, 2]),
                    (ChatTarget::Allies, vec![1]),
                    (ChatTarget::Listeners, vec![1]),
                ] {
                    for line in [
                        "/page Friend private",
                        "/page\tFriend private",
                        "/r\nprivate",
                        "  /REPLY private",
                        "/r private",
                        "/on",
                        "/page",
                        "/私聊 Friend private",
                        "/ОТВЕТ private",
                        "/回　private",
                        "/在线 Friend",
                    ] {
                        let effects = type_line(ctx, session, &strings, mode, target, line);
                        assert!(queued(session).is_empty(), "{target:?} {width} {line}");
                        assert!(
                            effects.watcher_chats.is_empty() && effects.pause_commands.is_empty()
                        );
                        assert!(
                            ctx.messages
                                .messages()
                                .iter()
                                .all(|m| !m.text.contains("private"))
                        );
                        if width == 1200 {
                            assert_eq!(
                                ctx.messages.messages().last().unwrap().text,
                                crate::i18n::tr("VERA:LobbyCommandOnly")
                            );
                        }
                    }
                    type_line(ctx, session, &strings, mode, target, "ok");
                    let sent = queued(session);
                    assert!(
                        sent.iter()
                            .any(|(to, text)| *to == peers && text.contains('k'))
                    );
                }
            });
        }
    });
}

#[test]
fn a_wrapped_command_cannot_send_its_tail_before_enter_or_after_cancellation() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        let mut effects = ChatEffects::default();
        with_room(mode, 1200, |ctx, session| {
            for end in [EditKey::Enter, EditKey::Escape, EditKey::RightClick] {
                assert!(open_edit(
                    ctx,
                    session,
                    &strings,
                    ChatTarget::All,
                    &mut effects
                ));
                keys(
                    ctx,
                    session,
                    &strings,
                    mode,
                    format!("/page Friend {} /pause", "private ".repeat(40))
                        .encode_utf16()
                        .map(EditKey::Unit),
                    &mut effects,
                );
                assert!(queued(session).is_empty());
                assert!(
                    ctx.messages
                        .messages()
                        .iter()
                        .all(|m| !m.text.contains("private"))
                );
                keys(ctx, session, &strings, mode, [end], &mut effects);
                assert!(queued(session).is_empty());
                assert!(effects.pause_commands.is_empty());
                type_line(ctx, session, &strings, mode, ChatTarget::All, "ok");
                assert_eq!(queued(session), [(vec![1, 2], "ok ".into())]);
            }
        });
    });
}

#[test]
fn match_commands_use_whole_words_and_only_protect_online_chat() {
    crate::test_fixture::on_game_stack(|| {
        let strings = Strings::new(None);
        for mode in [SessionMode::Wol, SessionMode::Lan] {
            with_room(mode, 1200, |ctx, session| {
                for line in [
                    "/pager",
                    "/road",
                    "/online",
                    "/replies",
                    "invite /page Friend",
                ] {
                    type_line(ctx, session, &strings, mode, ChatTarget::All, line);
                    assert_eq!(queued(session), [(vec![1, 2], format!("{line} "))]);
                }
                for (line, paused) in [("/pause", true), ("/resume", false)] {
                    let effects = type_line(ctx, session, &strings, mode, ChatTarget::All, line);
                    assert_eq!(effects.pause_commands, [paused]);
                    assert_eq!(queued(session), [(vec![1, 2], format!("{line} "))]);
                }
                if mode == SessionMode::Lan {
                    type_line(ctx, session, &strings, mode, ChatTarget::All, "/r local");
                    assert_eq!(queued(session), [(vec![1, 2], "/r local ".into())]);
                }
            });
        }
    });
}

#[test]
fn a_watcher_cannot_send_a_narrow_letter_from_a_rejected_command() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            for line in ["/page Friend", "i"] {
                assert!(open_watcher_edit(ctx, &strings, Some("Viewer")));
                let prefix = ctx.messages.list().edit_line().unwrap().text;
                let width = ctx.bit_font.text_width(&format!("{prefix}i")) as i32;
                // One pixel of spare room after the narrowest glyph.
                ctx.messages.list_mut().set_width(width + 8 + 10 + 1);
                let mut effects = ChatEffects::default();
                keys(
                    ctx,
                    session,
                    &strings,
                    mode,
                    line.encode_utf16()
                        .map(EditKey::Unit)
                        .chain([EditKey::Enter]),
                    &mut effects,
                );
                if line == "i" {
                    assert_eq!(effects.watcher_chats, ["i"]);
                } else {
                    assert!(effects.watcher_chats.is_empty());
                }
            }
        });
    });
}

#[test]
fn new_visible_commands_remain_private_after_public_wrap_or_editing() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let public = format!("{} ", "x".repeat(96));
            type_line(
                ctx,
                session,
                &strings,
                mode,
                ChatTarget::All,
                &format!("{public}/r private"),
            );
            assert_eq!(queued(session), [(vec![1, 2], public)]);
            let mut effects = ChatEffects::default();
            assert!(open_edit(
                ctx,
                session,
                &strings,
                ChatTarget::All,
                &mut effects
            ));
            let prefix = ctx.messages.list().edit_line().unwrap().text;
            let width = ctx.bit_font.text_width(&format!("{prefix}/p")) as i32;
            ctx.messages.list_mut().set_width(width + 8 + 10 + 1);
            keys(
                ctx,
                session,
                &strings,
                mode,
                "/pa"
                    .encode_utf16()
                    .map(EditKey::Unit)
                    .chain([EditKey::Delete]),
                &mut effects,
            );
            assert_eq!(ctx.messages.list().edit_typed(), Some(&[][..]));
            keys(
                ctx,
                session,
                &strings,
                mode,
                "/r private"
                    .encode_utf16()
                    .map(EditKey::Unit)
                    .chain([EditKey::Enter]),
                &mut effects,
            );
            assert!(queued(session).is_empty());
        });
    });
}

#[test]
fn touch_keeps_a_keyboard_draft_and_a_separate_beacon_edit_distinct() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
            let mut beacons = BeaconManager::default();
            let slot = beacons.store(0, [256, 256, 0], None).unwrap();
            assert!(open_edit(
                ctx,
                session,
                &strings,
                ChatTarget::All,
                &mut effects
            ));
            keys(
                ctx,
                session,
                &strings,
                mode,
                "ok".encode_utf16().map(EditKey::Unit),
                &mut effects,
            );
            send_line(
                ctx,
                session,
                &mut beacons,
                &ImeState::default(),
                &strings,
                mode,
                false,
                None,
                false,
                "/reply private",
                &mut effects,
            );
            assert!(queued(session).is_empty());
            assert!(ctx.messages.editing());
            keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
            assert_eq!(queued(session), [(vec![1, 2], "ok ".into())]);

            beacons.set_selected(0, slot);
            send_line(
                ctx,
                session,
                &mut beacons,
                &ImeState::default(),
                &strings,
                mode,
                false,
                None,
                false,
                "/page Friend private",
                &mut effects,
            );
            assert!(session.take_network_send_requests().is_empty());
            assert!(beacons.iter().next().unwrap().2.label().is_empty());
            assert!(open_beacon_edit(
                ctx,
                session,
                &mut beacons,
                &strings,
                mode,
                &mut effects
            ));
            send_line(
                ctx,
                session,
                &mut beacons,
                &ImeState::default(),
                &strings,
                mode,
                false,
                None,
                false,
                "/on marker",
                &mut effects,
            );
            assert!(
                matches!(session.take_network_send_requests().as_slice(),[NetworkSendRequest::BeaconText{text,..}] if String::from_utf16_lossy(text)=="/on marker ")
            );
        });
    });
}

#[test]
fn a_selected_marker_keeps_its_label_while_an_online_chat_command_wraps() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
            let mut beacons = BeaconManager::default();
            let slot = beacons.store(0, [256, 256, 0], None).unwrap();
            beacons.set_selected(0, slot);
            let original: Vec<_> = "hold".encode_utf16().collect();
            beacons
                .set_text(BeaconTarget::Selected, Some(&original))
                .unwrap();
            for line in [
                "/page Friend private".to_owned(),
                format!("{} /r　private!", "x".repeat(86)),
            ] {
                assert!(open_edit(
                    ctx,
                    session,
                    &strings,
                    ChatTarget::Listeners,
                    &mut effects
                ));
                for key in line
                    .encode_utf16()
                    .map(EditKey::Unit)
                    .chain([EditKey::Enter])
                {
                    apply_input(
                        ctx,
                        session,
                        &mut beacons,
                        &ImeState::default(),
                        &strings,
                        mode,
                        key,
                        &mut effects,
                    );
                }
                assert!(session.take_network_send_requests().is_empty());
                assert_eq!(beacons.iter().next().unwrap().2.label(), original);
            }
        });
    });
}

#[test]
fn clearing_a_clipped_watcher_line_allows_a_fresh_message() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
            assert!(open_watcher_edit(ctx, &strings, Some("Viewer")));
            let input = format!("/r {}", "a".repeat(98));
            keys(
                ctx,
                session,
                &strings,
                mode,
                input
                    .encode_utf16()
                    .map(EditKey::Unit)
                    .chain([EditKey::Delete; 97])
                    .chain("ok".encode_utf16().map(EditKey::Unit))
                    .chain([EditKey::Enter]),
                &mut effects,
            );
            assert_eq!(effects.watcher_chats, ["ok"]);
        });
    });
}

#[test]
fn explicit_send_protects_watchers_and_players() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        with_room(mode, 1200, |ctx, session| {
            for (watcher, verb) in [
                (false, "/reply "),
                (true, "/reply "),
                (false, "/r\t"),
                (true, "/page\tFriend "),
            ] {
                let mut effects = ChatEffects::default();
                send_line(
                    ctx,
                    session,
                    &mut BeaconManager::default(),
                    &ImeState::default(),
                    &Strings::new(None),
                    mode,
                    watcher,
                    Some("Viewer"),
                    false,
                    &format!("{verb}{}", "private ".repeat(22)),
                    &mut effects,
                );
                assert!(queued(session).is_empty());
                assert!(effects.watcher_chats.is_empty());
                assert_eq!(
                    ctx.messages.messages().last().unwrap().text,
                    crate::i18n::tr("VERA:LobbyCommandOnly")
                );
            }
        });
    });
}
