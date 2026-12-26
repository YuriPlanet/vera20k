use super::tests::test_message_ctx;
use super::*;
use crate::app::match_runtime::session::{NetworkReturnContext, NetworkSendRequest};

fn with_room(
    mode: SessionMode,
    width: i32,
    run: impl FnOnce(&mut MessageCtx<'_>, &mut MatchSession),
) {
    with_player_state(mode, width, false, run);
}

fn with_player_state(
    mode: SessionMode,
    width: i32,
    defeated: bool,
    run: impl FnOnce(&mut MessageCtx<'_>, &mut MatchSession),
) {
    with_roster(mode, width, defeated, false, ["Friend", "Rival"], run);
}

fn with_roster(
    mode: SessionMode,
    width: i32,
    defeated: bool,
    shared: bool,
    guests: [&str; 2],
    run: impl FnOnce(&mut MessageCtx<'_>, &mut MatchSession),
) {
    let mut launch = crate::skirmish_launch::battle_session("CHAT.MAP", &[]);
    for (idx, name) in [(1, guests[0]), (2, guests[1])] {
        let mut guest = launch.local_player().clone();
        guest.raw_slot_index = Some(idx);
        guest.slot.color_index = idx;
        if shared {
            guest.slot.start_position = crate::skirmish_launch::LaunchStartPosition::Position(1);
        }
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
    for (index, name) in ["Player", guests[0], guests[1]].into_iter().enumerate() {
        if shared && index == 2 {
            assert_eq!(session.network_source_owner(1), session.network_source_owner(2));
            continue;
        }
        let owner = sim.intern(&session.network_source_owner(index).unwrap());
        let mut house =
            crate::sim::house_state::HouseState::new(owner, 0, Some(country), true, 0, 10);
        house.set_ui_name_for_test(crate::sim::house_state::HouseUiName::handle(name));
        if index == 0 {
            house.set_is_defeated_for_test(defeated);
        }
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
            let NetworkSendRequest::Chat {
                recipients, text, ..
            } = request
            else {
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
            let public = format!("{} ", "x".repeat(86));
            for (line, expected) in [
                ("/page Friend private".to_owned(), vec![]),
                (format!("{public}/r　private!"), vec![(vec![1], public)]),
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
                assert_eq!(queued(session), expected);
                assert_eq!(beacons.iter().next().unwrap().2.label(), original);
            }
        });
    });
}

#[test]
fn wrapping_a_message_keeps_the_same_audience_and_pause_behavior_with_a_marker() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut beacons = BeaconManager::default();
            let slot = beacons.store(0, [256, 256, 0], None).unwrap();
            let public = format!("{} ", "x".repeat(96));
            for selected in [false, true] {
                for tail in ["/pause", " move"] {
                    let mut effects = ChatEffects::default();
                    assert!(open_edit(
                        ctx,
                        session,
                        &strings,
                        ChatTarget::Allies,
                        &mut effects
                    ));
                    keys(
                        ctx,
                        session,
                        &strings,
                        mode,
                        public.encode_utf16().map(EditKey::Unit),
                        &mut effects,
                    );
                    if selected {
                        beacons.set_selected(0, slot);
                    }
                    for key in tail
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
                    assert_eq!(
                        queued(session),
                        [(vec![1], public.clone()), (vec![1], format!("{tail} "))]
                    );
                    assert!(effects.pause_commands.is_empty());
                    assert!(beacons.iter().next().unwrap().2.label().is_empty());
                    beacons.clear_selection();
                }
            }
        });
    });
}

#[test]
fn a_refused_observer_chunk_keeps_command_checks_on_the_next_line() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_player_state(mode, 1200, true, |ctx, session| {
            let mut effects = ChatEffects::default();
            assert!(open_edit(
                ctx,
                session,
                &strings,
                ChatTarget::Listeners,
                &mut effects
            ));
            let text = format!("{} /r private", "x".repeat(96));
            keys(
                ctx,
                session,
                &strings,
                mode,
                text.encode_utf16().map(EditKey::Unit),
                &mut effects,
            );
            assert_eq!(ctx.messages.chat().target, ChatTarget::Listeners);
            keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
            assert!(queued(session).is_empty());
            assert!(
                ctx.messages
                    .messages()
                    .iter()
                    .all(|m| !m.text.contains("private"))
            );
            assert_eq!(
                ctx.messages.messages().last().unwrap().text,
                crate::i18n::tr("VERA:LobbyCommandOnly")
            );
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

fn compose(ctx: &mut MessageCtx<'_>, session: &mut MatchSession, mode: SessionMode, text: &str) {
    commit_text(
        ctx,
        session,
        &mut BeaconManager::default(),
        &ImeState::default(),
        &Strings::new(None),
        mode,
        text,
        &mut ChatEffects::default(),
    );
}

#[test]
fn a_composition_commit_preserves_the_full_draft_until_enter() {
    crate::test_fixture::on_game_stack(|| {
        let strings = Strings::new(None);
        for mode in [SessionMode::Wol, SessionMode::Lan] {
            with_room(mode, 1200, |ctx, session| {
                let mut effects = ChatEffects::default();
                for (target, peers) in [
                    (ChatTarget::All, vec![1, 2]),
                    (ChatTarget::Allies, vec![1]),
                    (ChatTarget::Listeners, vec![1]),
                ] {
                    assert!(open_edit(ctx, session, &strings, target, &mut effects));
                    keys(
                        ctx,
                        session,
                        &strings,
                        mode,
                        "x".repeat(97).encode_utf16().map(EditKey::Unit),
                        &mut effects,
                    );
                    let echoes = ctx.messages.messages().to_vec();
                    compose(ctx, session, mode, "中");
                    assert!(queued(session).is_empty());
                    assert_eq!(ctx.messages.messages(), echoes);
                    assert_eq!(
                        ctx.messages.list().edit_ime_state(),
                        Some((format!("{}中", "x".repeat(97)), 98))
                    );
                    keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
                    assert_eq!(
                        queued(session),
                        [
                            (peers.clone(), "x".repeat(20)),
                            (peers, format!("{}中 ", "x".repeat(77)))
                        ]
                    );
                }
            });
        }
    });
}

#[test]
fn a_narrow_composition_waits_through_further_keys_and_can_be_cancelled() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        for width in [35, 215] {
            with_room(mode, width, |ctx, session| {
                let mut effects = ChatEffects::default();
                for end in [EditKey::RightClick, EditKey::Escape, EditKey::Enter] {
                    assert!(open_edit(
                        ctx,
                        session,
                        &strings,
                        ChatTarget::All,
                        &mut effects
                    ));
                    compose(ctx, session, mode, "候选");
                    let draft = "沙漠🌵".repeat(52);
                    compose(ctx, session, mode, &draft);
                    keys(
                        ctx,
                        session,
                        &strings,
                        mode,
                        "ok".encode_utf16().map(EditKey::Unit),
                        &mut effects,
                    );
                    assert!(queued(session).is_empty());
                    assert_eq!(
                        ctx.messages.list().edit_ime_state().unwrap().0,
                        format!("候选{draft}ok")
                    );
                    keys(ctx, session, &strings, mode, [end], &mut effects);
                    let sent = queued(session);
                    if end == EditKey::Enter {
                        let body: String = sent
                            .iter()
                            .map(|(to, part)| {
                                assert_eq!(to, &[1, 2]);
                                assert!(part.encode_utf16().count() <= 97);
                                part.as_str()
                            })
                            .collect();
                        assert_eq!(body, format!("候选{draft}ok "));
                    } else {
                        assert!(sent.is_empty());
                    }
                }
            });
        }
    });
}

#[test]
fn ordinary_wrapping_still_sends_but_composition_cannot_bypass_private_words() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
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
                "x".repeat(98).encode_utf16().map(EditKey::Unit),
                &mut effects,
            );
            assert_eq!(queued(session), [(vec![1, 2], "x".repeat(20))]);
            keys(
                ctx,
                session,
                &strings,
                mode,
                [EditKey::Escape],
                &mut effects,
            );
            for fit in [30, 100] {
                for line in [
                    format!("/r {}", "私".repeat(128)),
                    format!("{} /r private", "x".repeat(96)),
                    format!("{} /page Friend private", "x".repeat(96)),
                    format!("{} /r\tprivate", "x".repeat(96)),
                    format!("{} /page\nFriend private", "x".repeat(96)),
                ] {
                    assert!(open_edit(
                        ctx,
                        session,
                        &strings,
                        ChatTarget::All,
                        &mut effects
                    ));
                    let prefix = ctx.messages.list().edit_line().unwrap().text;
                    let width = ctx
                        .bit_font
                        .text_width(&format!("{prefix}{}", "x".repeat(fit)))
                        as i32;
                    ctx.messages.list_mut().set_width(width + 8 + 10 + 1);
                    compose(ctx, session, mode, &line);
                    assert!(queued(session).is_empty());
                    keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
                    assert!(queued(session).is_empty());
                    assert_eq!(
                        ctx.messages.messages().last().unwrap().text,
                        crate::i18n::tr("VERA:LobbyCommandOnly")
                    );
                }
            }
        });
    });
}

#[test]
fn selecting_a_beacon_does_not_publish_an_allied_draft_as_a_label() {
    crate::test_fixture::on_game_stack(|| {
        let strings = Strings::new(None);
        for mode in [SessionMode::Lan, SessionMode::Wol] {
            with_room(mode, 1200, |ctx, session| {
                let mut beacons = BeaconManager::default();
                let slot = beacons.store(0, [256, 256, 0], None).unwrap();
                let mut effects = ChatEffects::default();
                let input = |ctx: &mut MessageCtx<'_>,
                             session: &mut MatchSession,
                             key: EditKey,
                             beacons: &mut BeaconManager| {
                    apply_input(
                        ctx,
                        session,
                        beacons,
                        &ImeState::default(),
                        &strings,
                        mode,
                        key,
                        &mut ChatEffects::default(),
                    );
                };
                for key in [EditKey::Enter, EditKey::Escape] {
                    beacons.clear_selection();
                    assert!(open_edit(
                        ctx,
                        session,
                        &strings,
                        ChatTarget::Allies,
                        &mut effects
                    ));
                    let text = "中".repeat(150);
                    compose(ctx, session, mode, &text);
                    beacons.set_selected(0, slot);
                    input(ctx, session, key, &mut beacons);
                    let sent = queued(session);
                    if key == EditKey::Enter {
                        assert!(sent.iter().all(|(to, _)| to == &[1]));
                        assert_eq!(
                            sent.into_iter().map(|(_, s)| s).collect::<String>(),
                            format!("{text} ")
                        );
                    } else {
                        assert!(sent.is_empty());
                    }
                    assert!(beacons.iter().next().unwrap().2.label().is_empty());
                }
            });
        }
    });
}

#[test]
fn preedit_and_committed_text_preview_only_in_the_beacon_editor() {
    crate::test_fixture::on_game_stack(|| {
        let strings = Strings::new(None);
        for mode in [SessionMode::Lan, SessionMode::Wol] {
            with_room(mode, 1200, |ctx, session| {
                let mut effects = ChatEffects::default();
                let mut beacons = BeaconManager::default();
                let slot = beacons.store(0, [256, 256, 0], None).unwrap();
                for editing_label in [false, true] {
                    if editing_label {
                        assert!(open_beacon_edit(
                            ctx,
                            session,
                            &mut beacons,
                            &strings,
                            mode,
                            &mut effects
                        ));
                    } else {
                        assert!(open_edit(
                            ctx,
                            session,
                            &strings,
                            ChatTarget::Listeners,
                            &mut effects
                        ));
                        beacons.set_selected(0, slot);
                    }
                    let mut ime = ImeState::default();
                    ime.set_target(Some(ImeTarget::InGameChat));
                    ime.set_preedit("zhong".encode_utf16().collect(), 5);
                    composition_changed(
                        &ime,
                        ctx.messages,
                        &mut beacons,
                        ctx.sim_runtime,
                        session,
                        mode,
                        &mut effects.radar_events,
                    );
                    let label = |b: &BeaconManager| {
                        String::from_utf16_lossy(b.iter().next().unwrap().2.label())
                    };
                    assert_eq!(label(&beacons), if editing_label { "zhong_" } else { "" });
                    ime.set_preedit(Vec::new(), 0);
                    commit_text(
                        ctx,
                        session,
                        &mut beacons,
                        &ime,
                        &strings,
                        mode,
                        "中",
                        &mut effects,
                    );
                    assert_eq!(label(&beacons), if editing_label { "中_" } else { "" });
                    assert!(session.take_network_send_requests().is_empty());
                    apply_input(
                        ctx,
                        session,
                        &mut beacons,
                        &ime,
                        &strings,
                        mode,
                        EditKey::Enter,
                        &mut effects,
                    );
                    if editing_label {
                        assert!(matches!(
                            session.take_network_send_requests().as_slice(),
                            [NetworkSendRequest::BeaconText { .. }]
                        ));
                    } else {
                        assert_eq!(queued(session), [(vec![1], "中 ".into())]);
                    }
                }
            });
        }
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

#[test]
fn selecting_a_beacon_keeps_online_keyboard_chat_with_its_audience() {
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
            for target in [ChatTarget::Allies, ChatTarget::Listeners, ChatTarget::All] {
                for key in [EditKey::Escape, EditKey::Enter] {
                    beacons.clear_selection();
                    assert!(open_edit(ctx, session, &strings, target, &mut effects));
                    keys(
                        ctx,
                        session,
                        &strings,
                        mode,
                        "meet".encode_utf16().map(EditKey::Unit),
                        &mut effects,
                    );
                    beacons.set_selected(0, slot);
                    for input in [EditKey::Unit(u16::from(b'!')), key] {
                        apply_input(
                            ctx,
                            session,
                            &mut beacons,
                            &ImeState::default(),
                            &strings,
                            mode,
                            input,
                            &mut effects,
                        );
                    }
                    assert_eq!(beacons.iter().next().unwrap().2.label(), original);
                    if key == EditKey::Enter {
                        let peers = if target == ChatTarget::All {
                            vec![1, 2]
                        } else {
                            vec![1]
                        };
                        assert_eq!(queued(session), [(peers, "meet! ".into())]);
                    } else {
                        assert!(queued(session).is_empty());
                    }
                }
            }
        });
    });
}

#[test]
fn deleting_a_whole_command_with_a_dropped_tab_allows_new_chat() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
            assert!(open_edit(
                ctx,
                session,
                &strings,
                ChatTarget::Listeners,
                &mut effects
            ));
            keys(
                ctx,
                session,
                &strings,
                mode,
                "/r\t"
                    .encode_utf16()
                    .map(EditKey::Unit)
                    .chain([EditKey::Delete; 2])
                    .chain("ok".encode_utf16().map(EditKey::Unit))
                    .chain([EditKey::Enter]),
                &mut effects,
            );
            assert_eq!(queued(session), [(vec![1], "ok ".into())]);
        });
    });
}

#[test]
fn clearing_the_visible_tail_keeps_a_wrapped_command_private() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Wol;
        let strings = Strings::new(None);
        with_room(mode, 1200, |ctx, session| {
            let mut effects = ChatEffects::default();
            for separator in [' ', '\t'] {
                assert!(open_edit(
                    ctx,
                    session,
                    &strings,
                    ChatTarget::Allies,
                    &mut effects
                ));
                let line = format!("/r{separator}{}", "a".repeat(115));
                keys(
                    ctx,
                    session,
                    &strings,
                    mode,
                    line.encode_utf16().map(EditKey::Unit),
                    &mut effects,
                );
                let visible = ctx.messages.list().edit_typed().unwrap().len();
                assert!(visible > 0 && visible < 115);
                keys(
                    ctx,
                    session,
                    &strings,
                    mode,
                    std::iter::repeat_n(EditKey::Delete, visible)
                        .chain("private".encode_utf16().map(EditKey::Unit))
                        .chain([EditKey::Enter]),
                    &mut effects,
                );
                assert!(queued(session).is_empty());
                assert!(!ctx.messages.editing());
            }
        });
    });
}

/// A whole line sent through the chat box in a room of Player, Friend and
/// Rival, whom the Diplomacy screen has unticked.
fn box_say(ctx: &mut MessageCtx<'_>, session: &mut MatchSession, text: &str) -> bool {
    let mut effects = ChatEffects::default();
    ctx.messages.chat_box_mut().set_draft(text);
    let strings = Strings::new(None);
    box_submit(ctx, session, SessionMode::Wol, &strings, &mut effects).is_ok()
}

#[test]
fn the_chat_box_sends_each_line_only_where_it_says() {
    crate::test_fixture::on_game_stack(|| {
        with_room(SessionMode::Wol, 1200, |ctx, session| {
            ctx.messages.turn_chat_box_on();
            ctx.messages.chat_box_mut().set_modes(true, true);
            ctx.messages.chat_box_mut().open(Some(ChatTab::All));
            for (text, to, sent) in [
                ("hello", vec![1], "hello"),
                ("/w Rival one", vec![2], "one"),
                ("/pm friend two", vec![1], "two"),
            ] {
                assert!(box_say(ctx, session, text), "{text}");
                assert_eq!(queued(session), [(to, sent.to_owned())], "{text}");
            }
            // No one by that name in the match: nothing leaves, even online,
            // the box shows nothing as sent, and the line stays.
            let before = ctx.messages.chat_box().lines(ChatTab::All, 50).len();
            for text in ["/w Zed secret", "/page Zed secret", "/on Zed"] {
                assert!(!box_say(ctx, session, text), "{text}");
                assert!(queued(session).is_empty(), "{text}");
                assert_eq!(ctx.messages.chat_box().draft(), text);
            }
            let shown = ctx.messages.chat_box().lines(ChatTab::All, 50).len();
            assert_eq!(shown, before);
        });
    });
}

#[test]
fn a_typed_lan_whisper_never_falls_back_to_a_shorter_name() {
    crate::test_fixture::on_game_stack(|| {
        let mode = SessionMode::Lan;
        let strings = Strings::new(None);
        with_roster(mode, 1200, false, false, ["Ann", "Ann Lee"], |ctx, session| {
            ctx.messages.turn_chat_box_on();
            ctx.messages.chat_box_mut().set_modes(true, false);
            let mut effects = ChatEffects::default();
            assert!(open_box(ctx, session, &strings, Some(ChatTab::All), &mut effects));
            let draft = "/w Ann Lee hello";
            compose(ctx, session, mode, draft);
            let target = ChatDestination::Player("Ann Lee".into());
            assert_eq!(ctx.messages.chat_box().label(), target);
            assert!(session.disconnect_network_participant(2));
            // A failed Enter reopens the edit. Retrying must also fail closed.
            for _ in 0..2 {
                keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
                assert!(queued(session).is_empty());
                assert_eq!(ctx.messages.chat_box().draft(), draft);
                assert_eq!(ctx.messages.chat_box().label(), target);
                assert!(ctx.messages.box_owns_edit());
            }

            // Changing the address to the shorter name is still possible.
            keys(
                ctx,
                session,
                &strings,
                mode,
                std::iter::repeat_n(EditKey::Delete, "Lee hello".len())
                    .chain("hi".encode_utf16().map(EditKey::Unit))
                    .chain([EditKey::Enter]),
                &mut effects,
            );
            assert_eq!(queued(session), [(vec![1], "hi".into())]);

            // A new, explicit phone command supersedes a click on Ann.
            // A narrow editor must keep the entire rejected line for retry.
            ctx.messages.chat_box_mut().click_name("Ann");
            ctx.messages.list_mut().set_width(80);
            let long = format!("{draft} {}", "x".repeat(120));
            box_line(ctx, session, mode, &strings, &long, &mut effects);
            assert!(queued(session).is_empty());
            assert_eq!(ctx.messages.chat_box().label(), target);
            let restored = ctx.messages.list().edit_ime_state().unwrap().0;
            assert_eq!(restored.trim_end(), long);
            keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
            assert!(queued(session).is_empty());
            assert_eq!(ctx.messages.chat_box().draft(), long);
        });
    });
}

#[test]
fn a_pm_the_observer_gate_refuses_stays_in_the_box() {
    crate::test_fixture::on_game_stack(|| {
        with_player_state(SessionMode::Wol, 1200, true, |ctx, session| {
            ctx.messages.turn_chat_box_on();
            ctx.messages.chat_box_mut().set_modes(true, true);
            assert!(!box_say(ctx, session, "/w Friend psst"));
            assert!(queued(session).is_empty());
            assert_eq!(ctx.messages.chat_box().draft(), "/w Friend psst");
        });
    });
}

#[test]
fn a_received_lines_translation_keeps_who_it_was_for() {
    use crate::net::lan_messages::ingame::ChatScope;
    for (scope, kind) in [
        (ChatScope::Unknown, ChatLineKind::Public),
        (ChatScope::All, ChatLineKind::Public),
        (ChatScope::Allied, ChatLineKind::Allied),
        (ChatScope::Private, ChatLineKind::PmFrom),
    ] {
        assert_eq!(received_kind(scope), kind);
        if scope == ChatScope::Private {
            assert_eq!(translated_kind(scope), ChatLineKind::PmTranslation);
        } else {
            assert_eq!(translated_kind(scope), kind);
        }
    }
}

/// A mute and the Diplomacy screen's Chat tick are one switch with the box on:
/// what it hides, it also stops sending to.
#[test]
fn a_mute_and_the_diplomacy_tick_are_one_switch() {
    crate::test_fixture::on_game_stack(|| {
        with_room(SessionMode::Wol, 1200, |ctx, session| {
            let host = ctx.sim_runtime;
            // Without the box a tick only chooses who gets the lines.
            set_house_chat(ctx.messages, session, host, 1, false);
            assert!(!ctx.messages.chat_box().is_muted("Friend"));
            set_house_chat(ctx.messages, session, host, 1, true);

            ctx.messages.turn_chat_box_on();
            ctx.messages.chat_box_mut().set_modes(true, true);
            let to = |ctx: &mut MessageCtx<'_>, session: &mut MatchSession, command: &str| {
                assert!(box_say(ctx, session, command), "{command}");
                assert!(box_say(ctx, session, "hello"));
                queued(session).into_iter().flat_map(|(to, _)| to).collect::<Vec<_>>()
            };
            assert!(to(ctx, session, "/mute friend").is_empty());
            assert!(house_muted(ctx.messages, session, host, 1));
            assert_eq!(to(ctx, session, "/unmute Friend"), [1]);
            assert_eq!(to(ctx, session, "/mute Rival"), [1]);
            assert_eq!(to(ctx, session, "/unmute Rival"), [1, 2]);

            set_house_chat(ctx.messages, session, host, 2, false);
            assert!(ctx.messages.chat_box().is_muted("Rival"));
            assert!(!ctx.messages.chat_box().is_muted("Friend"));
            set_house_chat(ctx.messages, session, host, 2, true);
            assert!(!ctx.messages.chat_box().is_muted("Rival"));
        });
    });
}

#[test]
fn pasted_separators_keep_commands_out_of_public_chat() {
    crate::test_fixture::on_game_stack(|| {
        let strings = Strings::new(None);
        for mode in [SessionMode::Wol, SessionMode::Lan] {
            with_room(mode, 1200, |ctx, session| {
                ctx.messages.turn_chat_box_on();
                ctx.messages.chat_box_mut().set_modes(true, mode == SessionMode::Wol);
                let mut effects = ChatEffects::default();
                for text in ["/w\tRival private", "/w\nRival private"] {
                    assert!(open_box(ctx, session, &strings, Some(ChatTab::All), &mut effects));
                    compose(ctx, session, mode, text);
                    keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
                    assert_eq!(queued(session), [(vec![2], "private".to_owned())]);
                }
                if mode == SessionMode::Wol {
                    assert!(open_box(ctx, session, &strings, Some(ChatTab::All), &mut effects));
                    compose(ctx, session, mode, "/on\tdetail");
                    keys(ctx, session, &strings, mode, [EditKey::Enter], &mut effects);
                    assert!(queued(session).is_empty());
                }
            });
        }
    });
}

#[test]
fn muting_one_controller_filters_a_shared_house_and_preserves_the_observer_gate() {
    crate::test_fixture::on_game_stack(|| {
        for defeated in [false, true] {
            with_roster(SessionMode::Wol, 1200, defeated, true, ["Friend", "Rival"], |ctx, session| {
                ctx.messages.turn_chat_box_on();
                ctx.messages.chat_box_mut().set_modes(true, true);
                assert!(box_say(ctx, session, "/mute Rival"));
                assert!(ctx.messages.chat().listens(1));
                assert!(box_say(ctx, session, "hello"));
                if defeated {
                    assert!(queued(session).is_empty());
                } else {
                    assert_eq!(queued(session), [(vec![1], "hello".to_owned())]);
                    assert!(box_say(ctx, session, "/w Rival hi"));
                    assert_eq!(queued(session), [(vec![2], "hi".to_owned())]);
                }
                assert!(box_say(ctx, session, "/unmute Rival"));
                assert!(box_say(ctx, session, "back"));
                assert_eq!(queued(session), [(vec![1, 2], "back".to_owned())]);
            });
        }
    });
}
