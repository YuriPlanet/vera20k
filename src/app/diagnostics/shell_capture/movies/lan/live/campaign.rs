//! Two full LAN clients on one installed mission. Only the host chooses a
//! campaign and moves a unit. The guest learns which unit from the received
//! order and selects it through tactical input before asking it to stop.
use super::*;
use crate::app::match_diagnostics::CommandExecutionObservation;
use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, StopRecord};
use crate::ui::multiplayer_setup::CAMPAIGN_SERIES;

impl LiveLanCapture {
    pub(super) fn shared_campaign(&self) -> bool {
        matches!(
            self.target,
            LanTarget::LiveCampaignHost | LanTarget::LiveCampaignGuest
        )
    }

    pub(super) fn select_campaign(&mut self, host: &mut dyn ShellCaptureHost) -> Result<()> {
        let value = {
            let owners = host.owners();
            let rules = active_rules(
                RulesSource::of(
                    owners.frontend.chrome.shell_route(),
                    owners.frontend.chrome.screen(),
                ),
                owners.shell_rules,
                owners.match_state.sim_runtime.rules(),
            );
            let view = setup::view(
                owners.renderer,
                &owners.frontend.setup_view_ctx(
                    owners.match_state.session,
                    owners.match_state.session_mode(),
                ),
                owners.dialogs,
                owners.shell_layout,
                owners.maps,
                rules,
                owners.process_assets,
                owners.strings,
            )
            .context("LAN host setup")?;
            let combo = view.combo(CAMPAIGN_SERIES).context("campaign picker")?;
            ensure!(
                combo.visible && combo.enabled,
                "host campaign picker disabled"
            );
            let value = setup::campaign_room::installed_campaign_choice(
                owners.frontend.network_setup_protocol.context("LAN setup")?,
                "ALL01UMD.MAP",
            )
            .context("first installed Allied mission")?;
            let choice = combo
                .choices
                .iter()
                .find(|c| c.value == value)
                .context("installed campaign choice")?;
            eprintln!("LAN campaign choice {}: {}", choice.value, choice.text);
            self.setup_catalog = Some(json!({"campaign":choice.text,"value":choice.value}));
            choice.value
        };
        entry::setup_apply_action(
            host,
            SetupAction::Select {
                control: CAMPAIGN_SERIES,
                value,
            },
        );
        ensure!(
            host.owners().match_state.session.campaign_room().is_some(),
            "campaign selection refused"
        );
        Ok(())
    }

    pub(super) fn campaign_start(&mut self, state: &ShellMatchView<'_>) -> Result<()> {
        let session = state.session;
        let stage = session
            .network_authored_start()
            .context("missing mission start")?;
        let room = session.campaign_room().context("missing campaign")?;
        let sim = &state
            .sim_runtime
            .runtime()
            .context("mission runtime")?
            .simulation;
        let owner = sim
            .session()
            .current_house()
            .context("viewer has no army")?;
        let name = sim.interner().resolve(owner);
        let house = sim.houses().index_of(owner).context("missing army")?;
        let local = stage.local_source.context("client has no source")?;
        let me = if self.host() { HOST_NAME } else { GUEST_NAME };
        ensure!(
            room.source(me) == Some(local),
            "incorrect local command source for {me}"
        );
        ensure!(
            room.series().starts_with("installed/")
                && room.playing_sources().len() == 2
                && room
                    .playing_sources()
                    .iter()
                    .all(|seat| seat.role.is_empty()),
            "expected two participants sharing an installed mission"
        );
        for player in [HOST_NAME, GUEST_NAME] {
            let source = room.source(player).context("missing controller")?;
            ensure!(
                sim.session().network_source_house(source) == Some(house),
                "source {source} does not control {name}"
            );
        }
        let credits = sim
            .houses()
            .get(&owner)
            .context("campaign economy")?
            .economy()
            .credits();
        self.map_admission = Some(json!({"player":me,"source":local,"map":stage.map_name,
            "house":name,"house_index":house,"primary_houses":stage.primary_houses,
            "starting_credits":credits,"map_sha256":room.map_sha256(),
            "effective_digest":stage.map_effective_digest}));
        eprintln!("LAN campaign startup {}", json!(self.map_admission));
        Ok(())
    }

    pub(super) fn campaign_command(
        &mut self,
        session: &MatchSession,
        execution: CommandExecutionObservation,
    ) -> Result<()> {
        let Some(actor) = execution.actor else {
            return Ok(());
        };
        let room = session.campaign_room().context("mission disappeared")?;
        let source = execution.record.house_id();
        let (input, target) = if let Some(record) = MegaMissionRecord::decode(&execution.record) {
            let MegaMissionOrder::Move { target_x, target_y } = record.order else {
                return Ok(());
            };
            ensure!(
                room.source(HOST_NAME) == Some(source) && self.actions.is_empty(),
                "unexpected Move source {source} on {actor}"
            );
            ensure!(
                self.actor.is_none_or(|id| id == actor),
                "different Move actor"
            );
            self.actor = Some(actor);
            self.origin = execution.cell;
            ("tactical Move", Some([target_x, target_y]))
        } else if StopRecord::decode(&execution.record).is_some() {
            ensure!(
                room.source(GUEST_NAME) == Some(source)
                    && self.actor == Some(actor)
                    && self.actions.len() == 1,
                "unexpected Stop by {source} on {actor}"
            );
            ensure!(
                execution.destination.is_none(),
                "Stop did not clear navigation"
            );
            self.stopped = true;
            ("Stop", None)
        } else {
            return Ok(());
        };
        ensure!(execution.applied, "rejected {input} by {source} on {actor}");
        let action = json!({"input":input,"source":source,"player":room.player(source),
            "actor":actor,"target":target,"applied":execution.applied,"application_frame":execution.frame,
            "scheduled_frame":execution.record.frame_stamp(),"cell":execution.cell,
            "destination":execution.destination,"mission":execution.mission});
        eprintln!("LAN campaign applied {action}");
        self.actions.push(action);
        Ok(())
    }

    pub(super) fn campaign_inputs(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        committed: u32,
        frame: u32,
    ) -> Result<()> {
        if committed >= self.required_frames() {
            ensure!(
                self.simple_inputs_applied()
                    && self.observed_movement
                    && self.stop_observation.position().is_some(),
                "incomplete campaign commands at {committed}: {:?}, last state {:?}",
                self.actions,
                self.actor_last_seen
            );
        }
        if committed < 20 {
            return Ok(());
        }
        if self.host() && self.actor.is_none() && committed.is_multiple_of(5) {
            if committed.is_multiple_of(150) {
                let owners = host.owners();
                let sim = &owners
                    .match_state
                    .sim_runtime
                    .runtime()
                    .context("mission runtime")?
                    .simulation;
                eprintln!(
                    "LAN campaign frame {committed} input locked={}",
                    sim.session().input_locked()
                );
            }
            if let Some((id, from, to)) = battle::campaign_move(host)? {
                self.actor = Some(id);
                self.origin = Some(from);
                self.event(frame, &format!("host clicked Move for unit {id} from {from:?} to {to:?} at simulation frame {committed}"));
            }
        } else if !self.host() && !self.stopped && self.observed_movement && self.actions.len() == 1
        {
            let id = self.actor.context("guest did not receive Move")?;
            if battle::campaign_can_stop(host, id)? {
                battle::mobile_stop_with_keyboard(host, id)?;
                self.stopped = true;
                self.event(frame, &format!("guest selected moving unit {id} and pressed Stop at simulation frame {committed}"));
            }
        }
        Ok(())
    }
}
