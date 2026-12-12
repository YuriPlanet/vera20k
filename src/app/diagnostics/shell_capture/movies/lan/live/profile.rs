//! Host-only actual page/combo/Back/recreate proof for process-retained profiles.
//! No member, slot choice or profile snapshot is injected into the owner.
use super::*;

#[derive(Default)]
pub(super) struct ProfileCheck {
    choice: usize,
    popup: SetupComboInput,
    before: Option<Value>,
    restored: Option<Value>,
    backed: bool,
    reconstructing: bool,
}
pub(super) enum ProfileStep {
    Ordinary,
    Waiting,
    Recreate,
    Exit,
}

impl ProfileCheck {
    pub(super) fn started(&self) -> bool {
        self.before.is_some() || self.choice != 0 || self.popup.pending()
    }
    pub(super) fn receipt(&self) -> Result<Value> {
        ensure!(
            self.before.is_some() && self.restored.is_some(),
            "extended profile capture incomplete"
        );
        Ok(
            json!({"process_id":std::process::id(),"before":self.before,"restored":self.restored,
            "input":"normal roster page buttons and presented combo popups, Back, Create, readback",
            "scope":"host-only process profile retention; no match or30-human acceptance claim"}),
        )
    }
    pub(super) fn step(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        rendered: PresentedShell,
        online: bool,
        frame: u32,
    ) -> Result<ProfileStep> {
        {
            let owners = host.owners();
            let lobby = if online {
                rendered == PresentedShell::WolLobby
                    && online::online_lobby_settled(&owners.frontend)
            } else {
                rendered == PresentedShell::LanLobby && lobby_settled(&owners.frontend)
            };
            if self.backed && lobby {
                self.backed = false;
                if self.restored.is_some() {
                    return Ok(ProfileStep::Exit);
                }
                self.reconstructing = true;
                return Ok(ProfileStep::Recreate);
            }
            if rendered != PresentedShell::NetworkSetup
                || !(if online {
                    online::online_setup_settled(&owners.frontend, owners.shell_layout, true)
                } else {
                    setup_settled(&owners.frontend, owners.shell_layout, true)
                })
            {
                return Ok(if self.backed {
                    ProfileStep::Waiting
                } else {
                    ProfileStep::Ordinary
                });
            }
            ensure!(
                owners
                    .match_state
                    .session
                    .network_setup()
                    .is_some_and(|launch| launch.humans.len() == 1)
                    && owners
                        .match_state
                        .session
                        .network_map_metadata()
                        .is_some_and(|meta| meta.player_capacity >= 30),
                "profile check needs the host alone on an admitted30-capable map"
            );
        }
        if self.reconstructing {
            let restored = snapshot(host.owners().match_state.session, frame)?;
            let before = self.before.as_ref().context("remembered profile")?;
            ensure!(
                restored["map"] == before["map"]
                    && restored["rows"]
                        .as_array()
                        .zip(before["rows"].as_array())
                        .is_some_and(|(after, before)| after[..8] == before[..8]
                            && after[29]["vacancy"] == before[29]["vacancy"]),
                "Back/Create lost extended or native setup choices"
            );
            self.restored = Some(restored);
            setup_button(host, crate::ui::multiplayer_setup::BACK)?;
            self.backed = true;
            self.reconstructing = false;
            return Ok(ProfileStep::Waiting);
        }
        if self.before.is_some() {
            return Ok(ProfileStep::Waiting);
        }
        // VERA's room lists only who is in it: the host adds an AI from its
        // Add AI row, the first open seat, and picks the AI's side.
        let choices = [
            (SetupColumn::Player, 1, 6),
            (SetupColumn::Country, 1, 0),
            (SetupColumn::Color, 1, 1),
        ];
        if let Some(&(column, row, value)) = choices.get(self.choice) {
            if self.popup.select(host, column, row, value)? {
                self.choice += 1;
            }
            return Ok(ProfileStep::Waiting);
        }
        {
            let owners = host.owners();
            let session = owners.match_state.session;
            ensure!(
                session.network_display_ai(1) == Some(crate::skirmish_launch::AiDifficulty::Hard)
                    && session
                        .network_row_choices(1)
                        .is_some_and(|slot| !slot.country_random
                            && !slot.color_random
                            && slot.color_index == 1),
                "actual combo choices were not applied"
            );
            self.before = Some(snapshot(session, frame)?);
        }
        setup_button(host, crate::ui::multiplayer_setup::BACK)?;
        self.backed = true;
        Ok(ProfileStep::Waiting)
    }
}

/// The existing profile and live-AI inputs share one rendered combo/scroll path.
#[derive(Default)]
pub(super) struct SetupComboInput {
    popup: Option<(u16, usize, i32)>,
}

impl SetupComboInput {
    pub(super) fn pending(&self) -> bool {
        self.popup.is_some()
    }

    /// Returns true only after the requested row was clicked on a presented popup.
    pub(super) fn select(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        column: SetupColumn,
        row: usize,
        value: i32,
    ) -> Result<bool> {
        if let Some((control, index, expected)) = self.popup.take() {
            let popup = {
                let owners = host.owners();
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                );
                let ctx = owners.frontend.setup_view_ctx(
                    owners.match_state.session,
                    owners.match_state.session_mode(),
                );
                let view = setup::view(
                    owners.renderer,
                    &ctx,
                    owners.dialogs,
                    owners.shell_layout,
                    owners.maps,
                    rules,
                    owners.process_assets,
                    owners.strings,
                )
                .context("presented setup combo")?;
                let dialog = setup::dialog(
                    owners.frontend.wol,
                    owners.shell_layout,
                    owners.match_state.session,
                    owners.match_state.session_mode(),
                );
                let open = setup_input::open_list(dialog, owners.dialogs);
                ensure!(
                    expected == value
                        && open.map(|(id, _)| id) == Some(control)
                        && view
                            .combo(control)
                            .is_some_and(|combo| combo.row as usize == row
                                && combo
                                    .choices
                                    .get(index)
                                    .is_some_and(|choice| choice.value == value)),
                    "setup popup changed before its rendered choice click"
                );
                open.context("presented setup popup geometry")?.1.popup
            };
            let Some(rect) = popup.row_rect(index) else {
                // Player shows only three rows. Scroll the retained item through
                // normal input, then require another presentation before clicking.
                let geometry = popup.scroll_geometry();
                let bar = geometry.scrollbar.context("setup popup scrollbar")?;
                let down = index >= popup.first + popup.visible_rows;
                let (x, y) = vera20k_gui::shell::list::scrollbar_arrow_origins(
                    bar,
                    geometry.metrics.arrow_h,
                )[usize::from(down)];
                setup_click(
                    host,
                    RectPx::new(x, y, bar.w - 2, geometry.metrics.arrow_h),
                );
                let owners = host.owners();
                let dialog = setup::dialog(
                    owners.frontend.wol,
                    owners.shell_layout,
                    owners.match_state.session,
                    owners.match_state.session_mode(),
                );
                ensure!(
                    setup_input::open_list(dialog, owners.dialogs).is_some_and(|(id, list)| {
                        id == control
                            && if down {
                                list.popup.first > popup.first
                            } else {
                                list.popup.first < popup.first
                            }
                    }),
                    "setup popup scrollbar did not advance toward the retained item"
                );
                self.popup = Some((control, index, value));
                return Ok(false);
            };
            setup_click(host, rect);
            let owners = host.owners();
            let dialog = setup::dialog(
                owners.frontend.wol,
                owners.shell_layout,
                owners.match_state.session,
                owners.match_state.session_mode(),
            );
            ensure!(
                setup_input::open_list(dialog, owners.dialogs).is_none(),
                "setup combo input did not close popup"
            );
            return Ok(true);
        }
        let control = setup_control_at_row(host, column, row)?.context("visible setup raw row")?;
        let (index, arrow_rect) = {
            let owners = host.owners();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            let ctx = owners.frontend.setup_view_ctx(
                owners.match_state.session,
                owners.match_state.session_mode(),
            );
            let view = setup::view(
                owners.renderer,
                &ctx,
                owners.dialogs,
                owners.shell_layout,
                owners.maps,
                rules,
                owners.process_assets,
                owners.strings,
            )
            .context("setup combo view")?;
            let combo = view.combo(control).context("setup combo")?;
            ensure!(
                combo.enabled && combo.visible,
                "setup combo is not interactive"
            );
            let index = combo
                .choices
                .iter()
                .position(|choice| choice.value == value)
                .context("legal setup item")?;
            let layout = setup_input::layout(
                owners.renderer,
                &ctx,
                owners.dialogs,
                owners.shell_layout,
                owners.maps,
                rules,
                owners.process_assets,
                owners.strings,
            );
            let face = layout.control_rect(control).context("setup combo face")?;
            (
                index,
                crate::ui::skirmish_shell::combo_arrow_hit_rect(face, layout.page.scale),
            )
        };
        setup_click(host, arrow_rect);
        let owners = host.owners();
        let dialog = setup::dialog(
            owners.frontend.wol,
            owners.shell_layout,
            owners.match_state.session,
            owners.match_state.session_mode(),
        );
        ensure!(
            setup_input::open_list(dialog, owners.dialogs).map(|(id, _)| id) == Some(control),
            "actual setup combo arrow did not open"
        );
        self.popup = Some((control, index, value));
        Ok(false)
    }
}

fn snapshot(session: &MatchSession, frame: u32) -> Result<Value> {
    let launch = session.network_setup().context("profile setup snapshot")?;
    Ok(json!({"render_frame":frame,"process_id":std::process::id(),
        "capacity":session.network_map_metadata().context("profile map metadata")?.player_capacity,
        "map":launch.selected_map_file,"rows":(0..30).map(|row|json!({
        "row":row,"vacancy":session.network_vacancy(row).map(|v|format!("{v:?}")),
        "ai":session.network_display_ai(row).map(|v|format!("{v:?}")),"slot":session.network_row_choices(row)
    })).collect::<Vec<_>>() }))
}
