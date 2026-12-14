//! The online login flows: the continuation after an accepted login, the
//! persona and in-game pages with their answers and input, the guest's
//! loading completion, and the account popups over the login page.

use super::*;

impl WolCapture {
    /// `0x007864C0`'s continuation after an accepted login: the locale
    /// request answered (2, or unknown for the locale targets), then
    /// `0xFE`, `0x112` or the runner.
    pub(super) fn after_login(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        let requests = self.requests(host, frame)?;
        ensure!(
            requests
                == [WolServiceRequest::RequestLocales {
                    names: vec![NICKNAME.into()],
                }],
            "the login did not request the user's locale: {requests:?}"
        );
        let locale = if self.target.locale_unknown() { 0 } else { 2 };
        entry::wol_service_event(
            host,
            WolServiceEvent::UserLocales(Ok(vec![(NICKNAME.into(), locale)])),
        );
        self.event(frame, format!("controlled locale {locale}"));
        self.phase = if self.target.locale_unknown() {
            let requests = self.requests(host, frame)?;
            ensure!(
                requests == [WolServiceRequest::LocaleCount],
                "0xFE did not ask for the locale count: {requests:?}"
            );
            entry::wol_service_event(host, WolServiceEvent::LocaleCount(38));
            WolPhase::PersonaPage
        } else if self.target.asks_auto_login() {
            WolPhase::PersonaPage
        } else if self.target.quick_match() {
            WolPhase::Qm(quick_match::QmPhase::Runner)
        } else {
            WolPhase::Lobby
        };
        Ok(())
    }

    /// `0x112` or `0xFE` settled: drive the target's answer.
    pub(super) fn persona_page(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        use crate::app::shell_wol::WolPage;
        use crate::ui::wol_persona::{ACCEPT, DECLINE};
        let layout = {
            let owners = host.owners();
            crate::app::shell_wol::persona::layout(owners.frontend.wol, &owners.renderer.gpu)
                .context("persona layout")?
        };
        match self.target {
            WolTarget::AutoLoginQuery | WolTarget::LocaleQuery => {
                self.event(frame, "persona page settled");
                self.hover_settle(host);
            }
            WolTarget::AutoLoginDeclined => {
                welcome_click(
                    host,
                    crate::ui::skirmish_shell::checkbox_icon_rect(
                        layout
                            .rect_of(crate::ui::wol_persona::DO_NOT_ASK)
                            .context("0x112 Don't Ask")?,
                        layout.page.scale,
                    ),
                );
                welcome_click(host, layout.page.button_rect(DECLINE).context("0x112 No")?);
                ensure!(
                    host.owners().frontend.shell_exit.is_some(),
                    "Don't Ask and No did not close 0x112"
                );
                self.event(frame, "0x112 Don't Ask, No");
                self.phase = WolPhase::PersonaClosing;
            }
            WolTarget::LocaleChosen => {
                let (row_rect, locale) = {
                    let owners = host.owners();
                    let Some(WolPage::Locale(page)) = owners.frontend.wol.map(|visit| visit.page())
                    else {
                        bail!("0xFE is not open");
                    };
                    let (geometry, _) = crate::app::shell_wol::persona::list_view(owners.dialogs)
                        .context("0xFE list")?;
                    let locale = page.rows.get(2).context("0xFE rows")?.locale;
                    (geometry.row(2), locale)
                };
                welcome_click(host, row_rect);
                welcome_click(host, layout.page.button_rect(ACCEPT).context("0xFE OK")?);
                ensure!(
                    host.owners().frontend.shell_exit.is_some(),
                    "a row and OK did not close 0xFE"
                );
                self.event(frame, json!({"0xFE OK": locale}));
                self.chosen_locale = Some(locale);
                self.phase = WolPhase::PersonaClosing;
            }
            target => bail!("{target:?} has no persona page"),
        }
        Ok(())
    }

    /// A private message stays on the battlefield. Its arrival and the
    /// former pager shortcut must both leave the player in control.
    pub(super) fn ingame_page(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        let on_battlefield = |host: &dyn ShellCaptureHost| {
            let owners = host.owners();
            *owners.frontend.chrome.screen() == GameScreen::InGame
                && owners.match_state.menus.in_game_menu()
                    == crate::ui::pause_menu::InGameMenuState::Closed
                && !crate::app::shell_wol::page::open(owners.frontend.wol)
        };
        let before = host
            .owners()
            .match_state
            .messages
            .list()
            .messages()
            .len();
        entry::wol_service_event(
            host,
            WolServiceEvent::Page {
                from: member("Tanya", MEMBER_VOICE, ""),
                text: "where are you?".encode_utf16().collect(),
                ansi: true,
            },
        );
        {
            let owners = host.owners();
            let messages = owners.match_state.messages.list().messages();
            ensure!(
                messages.len() == before + 1
                    && messages
                        .last()
                        .is_some_and(|row| row.text.contains("(Tanya) where are you?"))
                    && on_battlefield(host),
                "expected one battlefield message and no page dialog"
            );
        }
        self.event(frame, "Private message displayed on the battlefield");
        let u = winit::keyboard::Key::Character("u".into());
        for key_state in [
            winit::event::ElementState::Pressed,
            winit::event::ElementState::Released,
        ] {
            entry::in_game_key_edge(
                host,
                winit::keyboard::KeyCode::KeyU,
                &u,
                &u,
                winit::keyboard::KeyLocation::Standard,
                key_state,
                false,
                key_state.is_pressed().then_some("u"),
                false,
            );
            ensure!(on_battlefield(host), "U opened a modal during the match");
        }
        self.page_tick = Some(
            host.owners()
                .match_state
                .sim_runtime
                .runtime()
                .context("the WOL match has no simulation")?
                .simulation
                .session()
                .tick(),
        );
        self.event(frame, "U left battlefield input active");
        self.phase = WolPhase::Settle(SETTLE_FRAMES);
        Ok(())
    }

    /// `0xCF` opened over `0x113` or C2: the target's name and text through
    /// the real input routes.
    pub(super) fn page_input(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        setup: bool,
    ) -> Result<()> {
        use crate::app::shell_wol::page;
        let layout = {
            let owners = host.owners();
            ensure!(
                page::page_dialog(owners.frontend.wol).is_some(),
                "Page did not open 0xCF"
            );
            page::page_layout(owners.renderer)
        };
        self.event(frame, "0xCF opened");
        let click = |host: &mut dyn ShellCaptureHost, rect: RectPx| {
            if setup {
                setup_click(host, rect);
            } else {
                welcome_click(host, rect);
            }
        };
        let key = |host: &mut dyn ShellCaptureHost,
                   code: Option<winit::keyboard::KeyCode>,
                   text: Option<&str>| {
            if setup {
                entry::setup_key_press(host, code, text);
            } else {
                entry::handle_wol_key(host, code, true, text);
            }
        };
        let (name, text) = match self.target {
            WolTarget::SetupPage => ("Boris", Some("Join my game")),
            WolTarget::PageFindStatus => ("Nobody", None),
            WolTarget::PageUserGone => ("Nobody", Some("hello")),
            _ => ("Tanya", Some("hello")),
        };
        click(host, layout.rect_of(0x5C1).unwrap_or_default());
        key(host, None, Some(name));
        match text {
            Some(text) => {
                // Leaving the name for the text locates it.
                click(host, layout.rect_of(0x540).unwrap_or_default());
                key(host, None, Some(text));
                ensure!(
                    crate::app::shell_wol::leaf::enabled(
                        host.owners().dialogs,
                        crate::ui::wol_page::PAGE_DIALOG,
                        crate::ui::wol_page::SEND
                    ),
                    "0xCF Page stayed disabled"
                );
                key(host, Some(winit::keyboard::KeyCode::Enter), None);
                self.event(frame, json!({"0xCF page": [name, text]}));
            }
            None => {
                key(host, Some(winit::keyboard::KeyCode::Tab), None);
                self.event(frame, json!({"0xCF Tab from": name}));
            }
        }
        self.phase = WolPhase::PageAnswers;
        Ok(())
    }

    /// The test service has answered `0xCF`'s locate and page.
    pub(super) fn page_answers(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        let (texts, status) = {
            let owners = host.owners();
            let Some(page) = crate::app::shell_wol::page::page_dialog(owners.frontend.wol) else {
                bail!("0xCF closed");
            };
            let texts: Vec<String> = page
                .lines
                .iter()
                .map(|line| String::from_utf16_lossy(&line.text))
                .collect();
            let csf = |key: &str| owners.strings.label(key, key);
            let done = match self.target {
                WolTarget::PageFindStatus => page.status == csf("TXT_FINDPAGE_NOT_ONLINE"),
                WolTarget::PageUserGone => texts.contains(&csf("TXT_PAGEUSERGONE")),
                WolTarget::SetupPage => texts.contains(&test_page_back("Boris")),
                _ => texts.contains(&test_page_back("Tanya")),
            };
            if !done {
                return Ok(());
            }
            if matches!(self.target, WolTarget::PageDialog | WolTarget::SetupPage) {
                let name = if self.target == WolTarget::SetupPage {
                    "Boris"
                } else {
                    "Tanya"
                };
                let echo = texts
                    .iter()
                    .any(|text| text.starts_with(&format!("[{NICKNAME}] ")));
                ensure!(
                    echo && texts.contains(&csf("TXT_PAGESENT")) && !page.status.is_empty(),
                    "0xCF lacks the echo, the result or the status: {texts:?} {:?}",
                    page.status
                );
                let line = test_page_back(name);
                let transcript = if self.target == WolTarget::SetupPage {
                    setup_chat_has(owners.frontend.multiplayer_setup, &line)?
                } else {
                    Self::chat_has(owners.frontend.wol, &line)?
                };
                ensure!(
                    transcript,
                    "the page back did not reach the transcript below"
                );
            }
            (texts, page.status.clone())
        };
        self.event(frame, json!({"0xCF lines": texts, "status": status}));
        restore_neutral_pointer(host);
        if self.target == WolTarget::SetupPage {
            entry::setup_cursor_moved(host);
            self.settle();
        } else {
            self.hover_settle(host);
        }
        Ok(())
    }

    pub(super) fn lobby_summary(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        watch_teams: Option<usize>,
    ) -> Result<()> {
        use crate::app::shell_wol::WolMatch;
        use crate::ui::wol_lobby::WolRoomSummary;

        const MATCH_ID: &str = "00000000-0000-4000-8000-000000000042";
        const RUNNING_ID: &str = "00000000-0000-4000-8000-000000000043";
        let watch = watch_teams.is_some();
        let many = watch_teams == Some(15);
        let (watch_room, watch_map, watch_format, teams, names) = if many {
            // The lobby's published limits: 80 bytes of room name and 64
            // characters of map name. Fourteen human players and one AI
            // fill fifteen independent teams; the two observers are seated.
            (
                "Friday Night Invitational Championship Finals at the Red Alert World Open Series",
                "Northern Frontier Crossing at the Foot of the Forgotten Mountain",
                "1v1v1v1v1v1v1v1v1v1v1v1v1v1v1",
                vec![1; 15],
                (1..=14).map(|i| format!("Player{i}")).collect(),
            )
        } else {
            (
                "Team Practice",
                "Tour of Egypt",
                "2v2",
                vec![2, 2],
                ["Tanya", "Boris", "Yuri"].map(String::from).into(),
            )
        };
        let summary = |map: &str, teams| WolRoomSummary {
            map: Some(map.into()),
            teams: Some(teams),
            observers: Some(2),
            computers: Some(1),
            ..Default::default()
        };
        let open = WolChannel {
            kind: GAME_CHANNEL,
            name: "Friday Night".into(),
            users: 9,
            max_users: 10,
            ping: 42,
            summary: Some(summary("Heck Freezes Over", vec![4, 4])),
            ..Default::default()
        };
        entry::wol_service_event(
            host,
            WolServiceEvent::Channels {
                kind: GAME_CHANNEL,
                channels: vec![open],
            },
        );
        // VERA: after the match to watch, one in play behind a password that
        // the player may not watch.
        entry::wol_service_event(
            host,
            WolServiceEvent::Matches(vec![
                WolMatch {
                    match_id: MATCH_ID.into(),
                    name: watch_room.into(),
                    map: watch_map.into(),
                    names,
                    watchers: 1,
                    max_watchers: 8,
                    summary: Some(summary(watch_map, teams)),
                    watchable: true,
                    keyed: false,
                    room_id: String::new(),
                    ..Default::default()
                },
                WolMatch {
                    match_id: RUNNING_ID.into(),
                    name: "Night Ladder".into(),
                    map: "Dry Heat".into(),
                    watchers: 0,
                    max_watchers: 0,
                    names: Vec::new(),
                    summary: Some(summary("Dry Heat", vec![1, 1])),
                    watchable: false,
                    keyed: true,
                    room_id: "00000000-0000-4000-8000-000000000044".into(),
                    ..Default::default()
                },
            ]),
        );

        let (titles, index, rect) = {
            let owners = host.owners();
            let layout =
                crate::app::shell_wol::lobby::layout(owners.frontend.wol, &owners.renderer.gpu);
            let ui = &Self::lobby(owners.frontend.wol)?.ui;
            let rows = &ui.game_rows;
            let running = crate::i18n::tr("VERA:RunningListTag");
            ensure!(
                rows.len() == 3
                    && !rows[0].watch
                    && rows[1].watch
                    && rows[1].name == MATCH_ID
                    && rows[2].name == RUNNING_ID
                    && rows[2].greyed
                    && rows[2].keyed
                    && rows[2].tag.as_deref() == Some(running.as_str()),
                "unexpected room, match and running rows"
            );
            let titles = rows.iter().map(|row| row.text.clone()).collect::<Vec<_>>();
            ensure!(
                titles[0] == "Friday Night - 4v4 - Heck Freezes Over"
                    && titles[1] == format!("{watch_room} - {watch_format} - {watch_map}")
                    && titles[2] == "Night Ladder - 1v1 - Dry Heat",
                "unexpected lobby titles: {titles:?}"
            );
            let index = usize::from(watch);
            let geometry = ui.shown_geometry(
                lobby_ui::GAMES,
                layout.control_rect(lobby_ui::GAMES).unwrap_or_default(),
                rows.len(),
                layout.page.scale,
            );
            let rect = geometry.row(index - ui.list_top(lobby_ui::GAMES));
            (titles, index, rect)
        };
        // Hit the far edge of the row as well as its name. The source id
        // remains the click target even where a long visible title is clipped.
        for x in [rect.x + rect.w - 2, rect.x + 3] {
            set_pointer_to_rect(host, RectPx::new(x, rect.y, 1, rect.h));
            entry::handle_wol_mouse_move(host);
            let owners = host.owners();
            let ui = &Self::lobby(owners.frontend.wol)?.ui;
            ensure!(
                ui.hovered() == Some(lobby_ui::GAMES)
                    && ui.row_at(lobby_ui::GAMES, x, rect.y + 1) == Some(index),
                "the pointer missed the game row at {x}"
            );
        }
        let help = lobby_status_help(host);
        let (size, seats, limit, capacity_key) = if watch {
            (2, 1, 8, "VERA:LobbyWatchCapacity")
        } else {
            (4, 9, 10, "VERA:LobbyRoomCapacity")
        };
        let team =
            |number| crate::i18n::tr_count("VERA:LobbyTeamSeats", size as u8, &[("team", &number)]);
        let mut details = if many {
            vec![format!("{}: 15", crate::i18n::tr("VERA:Teams"))]
        } else {
            vec![team(1), team(2)]
        };
        details.extend([
            crate::i18n::tr_count("VERA:LobbySpectators", 2u32, &[]),
            crate::i18n::tr_fill("VERA:LobbyAiCount", &[("count", &1)]),
            crate::i18n::tr_fill(capacity_key, &[("count", &seats), ("max", &limit)]),
        ]);
        ensure!(
            help == details.join(" - "),
            "incomplete status help for row {index}: {help}"
        );
        self.event(
            frame,
            json!({"room and watch titles": titles, "hovered row": index, "status help": help}),
        );
        self.settle();
        Ok(())
    }

    pub(super) fn hover_settle(&mut self, host: &mut dyn ShellCaptureHost) {
        restore_neutral_pointer(host);
        entry::handle_wol_mouse_move(host);
        self.settle();
    }

    /// Once the local loader reports 100, the controlled guest finishes too.
    pub(super) fn complete_peer_loading(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
    ) -> Result<()> {
        let reports = host
            .owners_mut()
            .match_state
            .session
            .take_network_loading_progress_reports();
        if !reports.contains(&100) {
            return Ok(());
        }
        ensure!(
            entry::accept_loading_progress(host, 1, 100),
            "controlled guest completion was refused"
        );
        self.route.push(json!({"frame": frame,
            "action": "controlled guest loading completion after the local report",
            "reports": reports}));
        Ok(())
    }
}

impl WolCapture {
    /// Create Account, Forgot Password or Delete Account over the online
    /// login page. The lobby's answers come in place, so nothing reaches the
    /// live lobby.
    pub(super) fn account_popup(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        target: WolTarget,
        layout: &crate::ui::wol_login::WolLoginLayout,
    ) -> Result<()> {
        use crate::ui::wol_account::{
            AccountFormAction, AccountRequest, AccountSuccess, FORM_OK, FormKind,
        };
        use crate::ui::wol_login::{CREATE_ACCOUNT, DELETE_ACCOUNT, FORGOT_PASSWORD};
        const PASSWORD: &str = "s3cret-pw";
        let control = match target {
            WolTarget::ModernForgotPassword => FORGOT_PASSWORD,
            WolTarget::ModernDeleteAccount => DELETE_ACCOUNT,
            _ => CREATE_ACCOUNT,
        };
        welcome_click(host, button(layout, control)?);
        match target {
            WolTarget::ModernForgotPassword => {
                account_type(host, &["Player"]);
                {
                    let owners = host.owners_mut();
                    let (login, ui) = login_mut(owners.frontend.wol, owners.dialogs)?;
                    let form = login.account.as_mut().context("Forgot Password")?;
                    ensure!(
                        matches!(
                            form.activate(ui, FORM_OK),
                            Some(AccountFormAction::Send(AccountRequest::Forgot { .. }))
                        ) && form.answered(ui, Ok(AccountSuccess::Accepted)).is_none()
                            && form.kind == FormKind::Reset,
                        "Forgot Password did not move on to its code"
                    );
                }
                account_type(host, &["123456", PASSWORD, PASSWORD]);
                self.event(frame, "Forgot Password: code and new password typed");
            }
            WolTarget::ModernDeleteAccount => {
                account_type(host, &["player+delete@example.com", PASSWORD]);
                self.event(frame, "Delete Account: email and password typed");
            }
            _ => {
                account_type(host, &["Player", "player@example.com", PASSWORD, PASSWORD]);
                self.event(frame, "Create Account filled in");
                if target == WolTarget::ModernAccountCode {
                    {
                        let owners = host.owners_mut();
                        let (login, ui) = login_mut(owners.frontend.wol, owners.dialogs)?;
                        let form = login.account.as_mut().context("Create Account")?;
                        ensure!(
                            matches!(form.activate(ui, FORM_OK), Some(AccountFormAction::Send(_)))
                                && form.answered(ui, Ok(AccountSuccess::Accepted)).is_none()
                                && form.kind == FormKind::Verify,
                            "Create Account did not move on to its code"
                        );
                    }
                    account_type(host, &["123456"]);
                    self.event(frame, "the mailed code typed");
                }
            }
        }
        let owners = host.owners_mut();
        let (login, ui) = login_mut(owners.frontend.wol, owners.dialogs)?;
        let form = login.account.as_ref().context("account popup")?;
        ensure!(
            form.ok_enabled(ui),
            "the filled account popup kept OK disabled"
        );
        Ok(())
    }
}
