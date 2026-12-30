//! The match's side of the dropship loadout screen
//! ([`DropshipScreen`](crate::app::dropship_screen::DropshipScreen)): its
//! picks go into the match as records, its status and players come from the
//! match, and it closes when the battle begins.

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::dropship_overlay::{Choosing, Wait, phase_wait, players, wait_text};
use crate::app::dropship_screen::{DropshipScreen, ScreenView};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::{GameScreen, PlatformState};

/// Runs `f` on the open screen with the loadout keys and rules, then plays
/// the sound its input asked for. `None` when no screen is open.
pub(crate) fn with_screen<R>(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    f: impl FnOnce(
        &mut DropshipScreen,
        &crate::sim::dropship_loadout::DropshipLoadouts,
        &crate::rules::ruleset::RuleSet,
    ) -> R,
) -> Option<R> {
    let runtime = match_state.sim_runtime.runtime()?;
    let screen = match_state.dropship_screen.as_mut()?;
    let rules = &runtime.resources.rules;
    let out = f(
        screen,
        runtime.simulation.session().dropship_loadouts(),
        rules,
    );
    let (sound, names) = screen.take_sounds();
    if let Some(sound) = sound {
        crate::app::ui_sound::play_ui_sounds(
            Some(rules),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sound.into(),
        );
    }
    for name in names {
        if let (Some(sfx), Some(catalog)) =
            (audio.sfx_player.as_mut(), process_assets.audio_catalog())
        {
            sfx.play_sound(&name, catalog.sounds());
        }
    }
    Some(out)
}

/// Space, Enter and Continue accept the picks (`Dropship_Screen` 0x004B6C30),
/// though not under the layout editor. The screen stays, locked, until the
/// loadout phase closes ([`service`]).
pub(crate) fn commit(match_state: &mut MatchState) {
    let editing = match_state
        .dropship_screen
        .as_ref()
        .is_some_and(DropshipScreen::editing_layout);
    if !editing {
        commit_picks_so_far(match_state);
    }
}

/// Whether the game still replays a match this player rejoined: their input
/// has no place in it yet, and the picks they made before are on their way.
fn rejoining(match_state: &MatchState) -> bool {
    match_state
        .live_network
        .as_ref()
        .is_some_and(|live| live.restoring_match())
}

/// Sends the picks so far as the player's loadout and locks the screen: on
/// [`commit`], and when the screen closes before it, so the phase never waits
/// on a screen that is gone.
pub(crate) fn commit_picks_so_far(match_state: &mut MatchState) {
    let (Some(screen), Some(runtime)) = (
        match_state.dropship_screen.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    if screen.committed() || rejoining(match_state) {
        return;
    }
    let sim = &runtime.simulation;
    let owner = sim.interner().resolve(screen.house()).to_owned();
    let (draft, command) =
        screen.loadout_record(sim.session().dropship_loadouts(), &runtime.resources.rules);
    if match_state.try_schedule_command(&owner, command).is_some()
        && let Some(screen) = match_state.dropship_screen.as_mut()
    {
        screen.lock(draft);
    }
}

/// Runs with every pass of the match, drawn or not. A player still choosing
/// sends each changed draft, so observers, live watchers and the replay (a
/// skirmish's too) see every pick as it is made, and the countdown's end
/// accepts the last one. Once the match has accepted a loadout, the screen
/// shows it, locked; while the game rejoins a match, the screen follows the
/// picks made before. Returns whether the battle has begun, which closes it.
pub(crate) fn service(match_state: &mut MatchState) -> bool {
    let rejoining = rejoining(match_state);
    await_records_after_an_outage(match_state);
    if wait(match_state) == Some(Wait::Over) {
        match_state.dropship_screen = None;
        return true;
    }
    say_still_choosing(match_state);
    let (Some(screen), Some(runtime)) = (
        match_state.dropship_screen.as_mut(),
        match_state.sim_runtime.runtime(),
    ) else {
        return false;
    };
    let sim = &runtime.simulation;
    let Some(record) = screen.follow_match(sim, &runtime.resources.rules, rejoining) else {
        return false;
    };
    let owner = sim.interner().resolve(screen.house()).to_owned();
    if let Some(tick) = match_state.try_schedule_command(&owner, record.command()) {
        let until = crate::app::input::commands::command_executed_by(
            &match_state.sim_runtime,
            match_state.live_network.as_ref(),
            tick,
        );
        if let Some(screen) = match_state.dropship_screen.as_mut() {
            screen.draft_sent(record, until);
        }
    }
    false
}

/// In relay-ordered play a player still choosing says so every few seconds,
/// whether they change anything or not: one who dropped out falls silent, and
/// the others need not wait out the countdown for them. A game that lost the
/// connection cannot say so until it is back.
fn say_still_choosing(match_state: &mut MatchState) {
    let (Some(live), Some(screen), Some(runtime)) = (
        match_state.live_network.as_ref(),
        match_state.dropship_screen.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let lost = live.recovery_status(now_ms as u32, sim.session().binary_frame())
        == Some(crate::net::live_commands::NetworkRecoveryStatus::Reconnecting);
    // The countdown stands still in a pause, and the records would pile up.
    let paused = live.multiplayer_pause().is_some_and(|pause| pause.paused);
    if !live.uses_sequenced_lockstep()
        || live.restoring_match()
        || lost
        || paused
        || !sim.dropship_phase_active()
    {
        return;
    }
    let Some(command) = screen.still_choosing(now_ms) else {
        return;
    };
    let owner = sim.interner().resolve(screen.house()).to_owned();
    if match_state.try_schedule_command(&owner, command).is_some()
        && let Some(screen) = match_state.dropship_screen.as_mut()
    {
        screen.said_choosing(now_ms);
    }
}

/// While the connection is down or the game catches up, the records this
/// player sent still wait to join the match, past the frame they were due by.
fn await_records_after_an_outage(match_state: &mut MatchState) {
    let (Some(live), Some(runtime)) = (
        match_state.live_network.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let session = runtime.simulation.session();
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
    if live.recovery_status(now, session.binary_frame()).is_none() {
        return;
    }
    let until = crate::app::input::commands::command_executed_by(
        &match_state.sim_runtime,
        Some(live),
        session.tick(),
    );
    if let Some(screen) = match_state.dropship_screen.as_mut() {
        screen.await_records_until(until);
    }
}

/// The wait the open screen shows.
fn wait(match_state: &MatchState) -> Option<Wait> {
    let screen = match_state.dropship_screen.as_ref()?;
    let runtime = match_state.sim_runtime.runtime()?;
    Some(phase_wait(
        &runtime.simulation,
        &runtime.resources.rules.general,
        screen.committed().then_some(screen.house()),
    ))
}

/// The screen's status line, and whether the start countdown runs: what the
/// connection is going through, else the wait, after the name of the
/// teammate who confirmed the loadout for this player too.
fn status_line(match_state: &MatchState) -> Option<(String, bool)> {
    let connection = match_state
        .messages
        .list()
        .notice(crate::ui::messages::NoticeSlot::Network);
    if let Some(notice) = connection {
        return Some((notice.to_owned(), false));
    }
    let wait = wait(match_state)?;
    let text = wait_text(&wait)?;
    let text = match teammate_who_continued(match_state) {
        Some(name) => {
            let continued =
                crate::i18n::tr_fill("VERA:DropshipTeammateContinued", &[("name", &name)]);
            format!("{continued} {text}")
        }
        None => text,
    };
    Some((text, matches!(wait, Wait::Starting(_))))
}

/// The teammate on this player's House who confirmed its loadout.
fn teammate_who_continued(match_state: &MatchState) -> Option<String> {
    let screen = match_state.dropship_screen.as_ref()?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let own = sim.session().local_shared_house_source()?;
    let session = &match_state.session;
    let index = session
        .network_owner_sources(sim.interner().resolve(screen.house()))
        .into_iter()
        .find(|&index| {
            session.network_source_sender(index).is_some_and(|sender| {
                sender != own
                    && sim
                        .session()
                        .dropship_loadouts()
                        .continued_senders()
                        .any(|other| other == sender)
            })
        })?;
    Some(crate::app::match_runtime::network_match::participant_name(
        session, index,
    ))
}

/// The match as the players' lines read it; `None` without a running world.
pub(crate) fn choosing<'a>(
    match_state: &'a MatchState,
    strings: &'a Strings,
) -> Option<Choosing<'a>> {
    Some(Choosing {
        runtime: match_state.sim_runtime.runtime()?,
        session: &match_state.session,
        presentation: &match_state.match_presentation,
        strings,
    })
}

/// Draws the open screen.
pub(crate) fn render(
    platform: &PlatformState,
    renderer: &RendererState,
    page: &GameScreen,
    strings: &Strings,
    match_state: &mut MatchState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let cursor = page_cursor_frame(platform, renderer, page, match_state).map(|frame| {
        let input = &match_state.input;
        (frame, [input.cursor_x(), input.cursor_y()])
    });
    let status = status_line(match_state);
    let players = choosing(match_state, strings)
        .filter(|_| match_state.session_mode().is_network())
        .map_or_else(Vec::new, players);
    let Some(screen) = match_state.dropship_screen.as_mut() else {
        return;
    };
    let view = ScreenView {
        renderer,
        strings,
        host: &match_state.sim_runtime,
        presentation: &match_state.match_presentation,
        size: [
            renderer.render_width(page) as i32,
            renderer.render_height(page) as i32,
        ],
        status,
        players,
        cursor,
    };
    crate::app::dropship_screen::render(screen, &view, encoder, destination);
}

/// The page's cursor frame (ShowCursor at the Ares 0x4B769B hook): `None`
/// when the window system takes the shell image instead.
fn page_cursor_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    page: &GameScreen,
    match_state: &mut MatchState,
) -> Option<usize> {
    if !platform.owns_pointer() {
        return None;
    }
    let sequence = match_state
        .match_presentation
        .shell_cursor()?
        .get(crate::app::types::CursorId::Default)?;
    if crate::app::input::hardware_cursor::takes_shell_cursor(
        platform,
        renderer,
        page,
        &match_state.input,
    ) {
        return None;
    }
    match_state
        .input
        .software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)
}
