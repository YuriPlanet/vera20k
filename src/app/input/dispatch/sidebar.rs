//! Sidebar input: wheel notches, build-strip scrolling, cameo presses and
//! sidebar actions, plus the local production-queue and EVA helpers they use.

use super::{
    centre_placement_on_factory, is_alt_held, is_ctrl_held, is_shift_held, open_pause_menu,
    press_super_weapon, queue_deploy_undeploy_for_selected, queue_selection_snapshot_command,
};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    cancel_build_by_type, preferred_command_owner, queue_build_by_type, schedule_command,
    suspend_build,
};
use crate::app::input::sidebar_eva;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::sidebar::SidebarAction;

/// The sidebar command one wheel notch resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WheelAction {
    /// Scroll the active build strip up one row.
    SidebarUp,
    /// Scroll the active build strip down one row.
    SidebarDown,
}

/// Resolve a wheel notch to its sidebar command.
///
/// gamemd's window procedure intercepts every wheel message and executes the
/// command named `SidebarDown` when the delta is negative and `SidebarUp`
/// otherwise — a zero delta goes up, because the test is a signed less-than.
/// Magnitude is not a multiplier: one message is one command is one row.
pub(crate) fn wheel_action(delta_lines: f32) -> WheelAction {
    if delta_lines < 0.0 {
        WheelAction::SidebarDown
    } else {
        WheelAction::SidebarUp
    }
}

/// The sidebar command a Winit wheel event issues, if any.
///
/// Winit also forwards touchpad phase boundaries and horizontal-only events.
/// Their zero vertical delta is no wheel notch, so it must not reach the
/// native sign mapping (which would interpret zero as SidebarUp).
/// winit 0.30.13, macOS View::scroll_wheel:
/// https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/macos/view.rs#L663-L701
pub(crate) fn wheel_notch(delta_lines: f32) -> Option<WheelAction> {
    (delta_lines != 0.0).then(|| wheel_action(delta_lines))
}

/// SidebarUp / SidebarDown (the wheel and their hotkeys): one row on the
/// active build strip.
///
/// SidebarClass::Scroll `0x006A6A00` queues the row in the strip's
/// PendingScroll; StripClass::AI moves it on the next Sidebar Action, like
/// the scroll arrows. The cursor position is deliberately not consulted. The
/// retail binding is a window message routed straight to a command, not a
/// hit-tested gadget, so the wheel scrolls the sidebar from anywhere on the
/// screen — and there is no world zoom in gamemd for the wheel to reach instead.
pub(crate) fn sidebar_scroll_command(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    settings: &RetailOptionsProfile,
    action: WheelAction,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    let Some(visible_rows) = current_sidebar_view(&match_state.match_presentation)
        .map(|view| view.layout.side2_tile_count)
    else {
        return;
    };
    // VERA: over a grid of build pictures the side's layout added, the wheel
    // scrolls that grid, a row a notch; anywhere else it scrolls the
    // sidebar's own strip as the original does.
    let (x, y) = crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .point_to_layout(match_state.input.cursor_x, match_state.input.cursor_y);
    let over = current_sidebar_view(&match_state.match_presentation).and_then(|view| {
        view.added_grids
            .iter()
            .find(|grid| grid.rect.contains(x, y))
            .copied()
    });
    if let Some(grid) = over {
        let scroll = &mut match_state.match_presentation.added_grid_scroll;
        if scroll.len() <= grid.part {
            scroll.resize(grid.part + 1, 0);
        }
        scroll[grid.part] = if action == WheelAction::SidebarDown {
            (grid.scroll_rows + 1).min(grid.max_scroll_rows)
        } else {
            grid.scroll_rows.saturating_sub(1)
        };
        return;
    }
    let presentation = &mut match_state.match_presentation;
    presentation.sidebar_projection.model.queue_scroll(
        presentation.active_sidebar_tab,
        action == WheelAction::SidebarDown,
        visible_rows,
        1,
    );
}

/// Look up a mobile unit cameo under layout coordinates `(x, y)` in `view`.
///
/// Observer strips, superweapons, and structure/defense cameos return `None`
/// so wheel notches over them keep scrolling the build strip.
pub(super) fn hovered_unit_cameo(
    view: &crate::ui::sidebar::SidebarView,
    rules: &crate::rules::ruleset::RuleSet,
    x: f32,
    y: f32,
) -> Option<(String, crate::sim::production::ProductionCategory, bool)> {
    if view.observer.is_some() {
        return None;
    }
    let item = view
        .items
        .iter()
        .find(|item| !item.is_superweapon && item.rect.contains(x, y))?;
    let category = rules
        .object(&item.type_id)
        .map(crate::sim::production::category_for_object)?;
    if sidebar_eva::is_structure_strip(category) {
        return None;
    }
    Some((item.type_id.clone(), category, item.at_build_limit))
}

/// Mouse-wheel increment/decrement when hovering directly over a mobile unit
/// production cameo (Infantry, Vehicle, Aircraft, or Ship).
///
/// Returns `true` if `[VERA] ScrollWheelQueue=` is enabled, the cursor is over
/// a unit cameo, and the wheel notch was consumed (including silent no-ops like
/// decrementing at 0 or incrementing at build limit so the strip does not jump
/// under the pointer). Returns `false` when the option is disabled, or for
/// structures, superweapons, observer view, or anywhere outside a unit cameo so
/// the caller falls through to [`sidebar_scroll_command`].
pub(crate) fn sidebar_cameo_wheel(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    action: WheelAction,
) -> bool {
    if !settings.scroll_wheel_queue()
        || crate::app::input::campaign_input::is_locked(match_state)
        || crate::app::input::layout_edit::active(&match_state.match_presentation)
    {
        return false;
    }
    let (x, y) = crate::app::state::sidebar_frame(
        platform,
        settings,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .point_to_layout(match_state.input.cursor_x, match_state.input.cursor_y);
    let Some((type_id, category, at_build_limit)) =
        current_sidebar_view(&match_state.match_presentation).and_then(|view| {
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            )?;
            hovered_unit_cameo(view, rules, x, y)
        })
    else {
        return false;
    };
    let shift = is_shift_held(&match_state.input);
    let wheel = match action {
        WheelAction::SidebarUp => sidebar_eva::CameoWheel::Increment,
        WheelAction::SidebarDown => sidebar_eva::CameoWheel::Decrement { shift },
    };
    let queue = local_queue_view(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
    );
    let type_iid = local_interned(&match_state.sim_runtime, &type_id);
    let own = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_factory(sim, sim.interner().get(&owner)?, type_iid?)
            .map(|factory| factory.cameo_state())
    });
    let request = type_iid.and_then(|id| {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_request(id)
    });
    let click = sidebar_eva::cameo_wheel(
        &queue,
        category,
        type_iid,
        own,
        request,
        wheel,
        at_build_limit,
    );
    if matches!(click.order, Some(sidebar_eva::CameoOrder::Abandon { .. })) {
        match_state.input.build_repeat.stop(&type_id);
    }
    let mut sounds = UiSounds::default();
    if click.sound {
        sounds.push(UiSound::GuiBuild);
    }
    if let Some(line) = click.eva {
        push_local_eva(&mut match_state.match_audio, line);
        crate::app::input::messages::post_eva_production_start(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            &mut sounds,
            settings,
            line,
            &type_id,
        );
        if line == sidebar_eva::EVA_CANCELED && sidebar_eva::cancel_names_clicked_type(click.order)
        {
            crate::app::input::messages::post_eva_cancel(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                &type_id,
                false,
            );
        }
    }
    let owner = preferred_command_owner(&match_state.sim_runtime).and_then(|name| {
        match_state
            .sim_runtime
            .runtime()?
            .simulation
            .interner()
            .get(&name)
    });
    if let (Some(runtime), Some(owner), Some(type_iid)) =
        (match_state.sim_runtime.runtime(), owner, type_iid)
    {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .record_cameo_click(
                &runtime.simulation,
                &runtime.resources.rules,
                owner,
                type_iid,
                click,
            );
        if own.is_none() && matches!(click.order, Some(sidebar_eva::CameoOrder::Abandon { .. })) {
            match_state
                .match_presentation
                .sidebar_projection
                .model
                .clear_production_request(type_iid);
        }
    }
    match click.order {
        Some(sidebar_eva::CameoOrder::Produce) => {
            queue_build_by_type(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                &type_id,
                1,
            );
        }
        Some(sidebar_eva::CameoOrder::Abandon { all }) => {
            cancel_build_by_type(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                &type_id,
                all,
            );
        }
        _ => {}
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
    true
}

/// The local player's queue of record, in queue order (empty without a sim).
pub(crate) fn local_queue_view(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<crate::sim::production::QueueItemView> {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return Vec::new();
    };
    match (
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        rules,
    ) {
        (Some(sim), Some(rules)) => {
            crate::sim::production::queue_view_for_owner(sim, rules, &owner)
        }
        _ => Vec::new(),
    }
}

/// The interned id a type name already has in the sim (never interns).
fn local_interned(sim_runtime: &SimHost, type_id: &str) -> Option<crate::sim::intern::InternedId> {
    sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.interner().get(type_id))
}

/// Speak an app-local EVA line (`VoxClass::PlayEVA(name, -1)` inside a click
/// handler): the entry's own `Type=`/`Priority=` route it.
pub(crate) fn push_local_eva(match_audio: &mut MatchAudioState, event: &str) {
    match_audio
        .sound_events
        .push(crate::audio::events::GameSoundEvent::Eva {
            event: event.to_string(),
            type_override: None,
        });
}

/// A press on a build cameo: `SelectClass::Action @ 0x006AAD00`'s decision
/// (`sidebar_eva::cameo_click`) against the local player's queue, then its
/// `GUIBuildSound`, EVA line and event.
///
/// `shift` also feeds VERA's own Shift repeat, off unless the player ticks
/// Shift-Click Batch Queue in Options. It is not a native input:
/// gamemd reads the modifier for the right button only (`0x006AAD66`), so an
/// unshifted or right-button press is byte-for-byte the ported decision. The
/// sound and the EVA line are spoken once per click regardless of the repeat.
/// When Ares plays in the game (`RuleSet::ares`) Shift repeats without the
/// option, five copies ([`sidebar_eva::produce_copies`]).
fn sidebar_cameo_press(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    press: sidebar_eva::CameoPress,
    at_build_limit: bool,
    shift: bool,
) {
    let Some(category) =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime)
            .and_then(|rules| rules.object(type_id))
            .map(crate::sim::production::category_for_object)
    else {
        return;
    };
    let queue = local_queue_view(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
    );
    let type_iid = local_interned(&match_state.sim_runtime, type_id);
    let linked_factory = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_factory(sim, sim.interner().get(&owner)?, type_iid?)
            .map(|factory| {
                (
                    factory.cameo_state(),
                    factory
                        .complete_object()
                        .and_then(|object| object.entity_id.map(|held| (object.type_id, held))),
                )
            })
    });
    // The linked Factory's state also decides whether Shift may repeat: a held
    // or finished build takes the resume/placement arm, not a fresh PRODUCE.
    let own_for_repeat = linked_factory.map(|(status, _)| status);
    // The scenario's rules, as the simulation reads them, not the Options
    // box: a change there waits for the next scenario.
    let building_production_queue =
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime)
            .is_some_and(|rules| rules.general.building_production_queue);
    let click = sidebar_eva::cameo_click_with_queue(
        &queue,
        category,
        type_iid,
        own_for_repeat,
        type_iid.and_then(|type_id| {
            match_state
                .match_presentation
                .sidebar_projection
                .model
                .cameo_request(type_id)
        }),
        press,
        at_build_limit,
        building_production_queue,
    );
    // VERA's own modifiers, all behind the Options page's Shift-Click Batch
    // Queue (`[VERA] ShiftQueue=`): Shift + right cancels a running build and
    // its copies at once; Ctrl + left builds a mobile type endlessly, and a
    // second Ctrl + left or any cancel ends that.
    let vera_keys = settings.shift_queue();
    let click = if vera_keys {
        sidebar_eva::shift_right_cancels_running(click, press)
    } else {
        click
    };
    let ctrl_repeat = vera_keys
        && press == sidebar_eva::CameoPress::Left
        && is_ctrl_held(&match_state.input)
        && super::build_repeat::repeats(category);
    let repeat = &mut match_state.input.build_repeat;
    if ctrl_repeat && repeat.stop(type_id) {
        sounds.push(UiSound::GuiBuild);
        return;
    }
    match click.order {
        Some(sidebar_eva::CameoOrder::Produce) if ctrl_repeat => {
            repeat.toggle(type_id);
        }
        Some(sidebar_eva::CameoOrder::Abandon { .. }) => {
            repeat.stop(type_id);
        }
        _ if click.then_abandon.is_some() => {
            repeat.stop(type_id);
        }
        _ => {}
    }
    if click.clear_building_placement {
        match_state.input.cancel_building_placement();
    }
    if click.sound {
        sounds.push(UiSound::GuiBuild);
    }
    if let Some(line) = click.eva {
        push_local_eva(&mut match_state.match_audio, line);
        // Accessibility: `EVA_Building` / `EVA_Training` / `EVA_Canceled`
        // name no object, but the clicked cameo's type key is right here.
        // Other click lines (hold, refusal, target select) post nothing.
        crate::app::input::messages::post_eva_production_start(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            line,
            type_id,
        );
        // A single ABANDON removed exactly this cameo's build. ABANDON_ALL
        // removed a set the voice does not name either, so it names nothing.
        if line == sidebar_eva::EVA_CANCELED && sidebar_eva::cancel_names_clicked_type(click.order)
        {
            crate::app::input::messages::post_eva_cancel(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                type_id,
                sidebar_eva::is_structure_strip(category),
            );
        }
    }
    let owner = preferred_command_owner(&match_state.sim_runtime).and_then(|name| {
        match_state
            .sim_runtime
            .runtime()?
            .simulation
            .interner()
            .get(&name)
    });
    if let (Some(runtime), Some(owner), Some(type_id)) =
        (match_state.sim_runtime.runtime(), owner, type_iid)
    {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .record_cameo_click(
                &runtime.simulation,
                &runtime.resources.rules,
                owner,
                type_id,
                click,
            );
    }
    match click.order {
        None => {}
        Some(sidebar_eva::CameoOrder::Produce) => {
            // The copies carry the current tick, so they execute in one frame in
            // issue order; the sound and EVA above were spoken once. Shift
            // repeats while the Options page's Shift-Click Batch Queue
            // (`[VERA] ShiftQueue=`) is ticked, `[VERA] ShiftQueueCount=` times,
            // and always when Ares plays in the game (`RuleSet::ares`; Ares.dll
            // 10064520, hook 0x6AB773).
            let ares = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            )
            .is_some_and(|rules| rules.ares());
            let repeat = sidebar_eva::produce_copies(
                category,
                own_for_repeat,
                shift,
                settings.shift_queue(),
                settings.shift_queue_count(),
                building_production_queue,
                ares,
            );
            // VERA's Alt + left click (same option): the new copies jump the
            // waiting builds of other types, through ordinary ABANDON and
            // PRODUCE events in one frame (`sidebar_eva::front_of_queue`).
            // A held or finished build of this type takes the resume arm.
            let appends = !matches!(
                own_for_repeat,
                Some(
                    crate::sim::production::BuildQueueState::Paused
                        | crate::sim::production::BuildQueueState::Done
                )
            );
            let front = (settings.shift_queue()
                && press == sidebar_eva::CameoPress::Left
                && is_alt_held(&match_state.input)
                && !sidebar_eva::is_structure_strip(category)
                && appends)
                .then(|| {
                    sidebar_eva::front_of_queue(
                        &queue,
                        category,
                        type_iid?,
                        repeat,
                        crate::app::shell_rules::active_rules(
                            rules_source,
                            shell_rules,
                            &match_state.sim_runtime,
                        )?
                        .general
                        .maximum_queued_objects,
                    )
                })
                .flatten();
            match front {
                Some((jumped, copies)) => {
                    let jumped: Vec<String> = jumped
                        .into_iter()
                        .filter_map(|id| {
                            let sim = &match_state.sim_runtime.runtime()?.simulation;
                            Some(sim.interner().resolve(id).to_string())
                        })
                        .collect();
                    for queued in &jumped {
                        cancel_build_by_type(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            rules_source,
                            shell_rules,
                            strings,
                            sounds,
                            settings,
                            queued,
                            false,
                        );
                    }
                    queue_build_by_type(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        rules_source,
                        shell_rules,
                        strings,
                        sounds,
                        settings,
                        type_id,
                        copies,
                    );
                    for queued in &jumped {
                        queue_build_by_type(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            rules_source,
                            shell_rules,
                            strings,
                            sounds,
                            settings,
                            queued,
                            1,
                        );
                    }
                }
                None => queue_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    type_id,
                    repeat,
                ),
            }
        }
        Some(sidebar_eva::CameoOrder::Suspend) => {
            suspend_build(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                type_id,
            );
            // Select6AB1D4 plays GUIBuildSound again before this ABANDON.
            if let Some(all) = click.then_abandon {
                sounds.push(UiSound::GuiBuild);
                cancel_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    type_id,
                    all,
                );
            }
        }
        Some(sidebar_eva::CameoOrder::Abandon { all }) => {
            cancel_build_by_type(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                type_id,
                all,
            );
        }
        Some(sidebar_eva::CameoOrder::Place) => {
            // Select6AB30D plays GUIBuildSound before ObjectFindFactory5F5C20
            // (0,0) at6AB31A, including repeated pending clicks. A null builder
            // instead queues ABANDON16 before EVA_UnableToComply6AB3A9.
            let ready_target =
                preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
                    let runtime = match_state.sim_runtime.runtime()?;
                    let sim = &runtime.simulation;
                    let rules = &runtime.resources.rules;
                    let owner_id = sim.interner().get(&owner)?;
                    // Select6AB2CC reads this linked Factory's actual product;
                    // an older cameo can still refer to a rearmed Factory.
                    let (held_type, held) = linked_factory?.1?;
                    let builder = crate::sim::production::ready_cameo_factory(sim, rules, held)?;
                    Some((
                        owner_id,
                        held,
                        sim.interner().resolve(held_type).to_string(),
                        sim.entities().get(held)?.category() == EntityCategory::Structure,
                        builder,
                    ))
                });
            let Some((owner_id, held, held_type, is_building, builder)) = ready_target else {
                return;
            };
            let Some(builder) = builder else {
                cancel_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    type_id,
                    false,
                );
                push_local_eva(
                    &mut match_state.match_audio,
                    sidebar_eva::EVA_UNABLE_TO_COMPLY,
                );
                return;
            };
            if !is_building {
                // Select6AB3D9..6AB459 emits PLACE11 using the requested
                // cameo's kind/Naval slot and index -1, without HasChanged.
                // The existing receiver resolves the current complete head.
                // Source: tools/sidebar_oracle/factory_sale_sidebar.md.
                let issued = match_state.sim_runtime.runtime().and_then(|runtime| {
                    let sim = &runtime.simulation;
                    let rules = &runtime.resources.rules;
                    let mut selection = crate::sim::production::ProductionSelection::for_type(
                        rules,
                        rules.object(type_id)?,
                    )?;
                    selection.type_index = -1;
                    //6AB3D9 reads the clicked type's Naval; EBP retains its
                    //type RTTI.6AB3F4 instead takes the House from the product.
                    let product_owner = sim.entities().get(held)?.owner();
                    let record = sim.encode_place_record(product_owner, selection, (0, 0))?;
                    Some((sim.interner().resolve(product_owner).to_owned(), record))
                });
                if let Some((owner, record)) = issued {
                    schedule_command(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        rules_source,
                        shell_rules,
                        strings,
                        sounds,
                        settings,
                        &owner,
                        Command::SynchronizedRecord { record },
                    );
                }
                return;
            }
            // ManualPlace4FB852 refuses while any building placement is pending.
            if match_state
                .input
                .begin_building_placement(&held_type, held, owner_id)
            {
                centre_placement_on_factory(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    settings,
                    builder,
                );
                // ManualPlace4FB881 calls UnselectAll48DC90 only on entry.
                // This existing owner clears immediate selection/follow and
                // schedules the authoritative membership commit. A clear has
                // no additions, so its effects do not depend on cursor mode.
                queue_selection_snapshot_command(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    sounds,
                    settings,
                    Vec::new(),
                    false,
                );
                let gadgets = &mut match_state.match_presentation.sidebar_gadget_state;
                gadgets.disable_cursor_modes();
            }
        }
    }
}

pub(crate) fn apply_sidebar_action(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    action: SidebarAction,
) {
    apply_sidebar_action_inner(
        platform,
        config,
        renderer,
        diag,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        persistence,
        settings,
        action,
    );
    super::commands::reconcile_paid_super_weapon_cursor(match_state);
}

fn apply_sidebar_action_inner(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    action: SidebarAction,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    match action {
        SidebarAction::None => {}
        // `RadarClass::AI @ 0x00653850`: input 0x80F3 (OPTBTN) writes
        // in-scenario state 1, the options menu; 0x80F2 (DIPLOBTN) goes
        // through the diplomacy owner's state 8/9 choice.
        SidebarAction::OpenPauseMenu => open_pause_menu(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
        ),
        SidebarAction::OpenDiplomacy => crate::app::input::diplomacy::open(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            crate::app::input::diplomacy::DiplomacyRequest::SidebarButton,
        ),
        SidebarAction::SelectTab(tab) => {
            // Retained strips own their rows; changing tabs only selects a strip.
            match_state.match_presentation.active_sidebar_tab = tab;
        }
        SidebarAction::CameoPress {
            type_id,
            right,
            shift,
            at_build_limit,
        } => {
            let press = if right {
                sidebar_eva::CameoPress::Right { shift }
            } else {
                sidebar_eva::CameoPress::Left
            };
            let mut sounds = UiSounds::default();
            sidebar_cameo_press(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                &type_id,
                press,
                at_build_limit,
                shift,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
        }
        SidebarAction::SuperWeaponPress { section, right } => {
            let mut sounds = UiSounds::default();
            press_super_weapon(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
                &section,
                right,
                true,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
        }
        SidebarAction::ToggleRepairMode | SidebarAction::ToggleSellMode => {
            use crate::ui::sidebar::gadget_flash::SelectionMode;
            let mode = if matches!(action, SidebarAction::ToggleRepairMode) {
                SelectionMode::Repair
            } else {
                SelectionMode::Sell
            };
            let has_building = match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| local_has_manageable_building(&runtime.simulation));
            let placement_armed = match_state.input.armed_building_type().is_some();
            if match_state
                .match_presentation
                .sidebar_gadget_state
                .toggle_selection_mode(mode, placement_armed, i32::from(has_building))
            {
                // NPatch (NPExt item 89, #2940): either selection-mode toggle
                // also drops the bare Super pointer.
                if crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                )
                .is_some_and(|rules| rules.npatch_fixes())
                    && match_state.input.armed_super_weapon_type().is_some()
                {
                    match_state.input.targeting_mode = None;
                    match_state.input.building_placement_preview = None;
                }
                let mut sounds = UiSounds::default();
                queue_selection_snapshot_command(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    Vec::new(),
                    false,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        shell_rules,
                        &match_state.sim_runtime,
                    ),
                    process_assets.audio_catalog(),
                    &mut audio.sfx_player,
                    sounds,
                );
            }
        }
        SidebarAction::Deploy => {
            let mut sounds = UiSounds::default();
            queue_deploy_undeploy_for_selected(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &mut sounds,
                settings,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    &match_state.sim_runtime,
                ),
                process_assets.audio_catalog(),
                &mut audio.sfx_player,
                sounds,
            );
        }
    }
}

/// The Repair and Sell modes need a building the issuing seat can manage.
pub(in crate::app::input) fn local_has_manageable_building(
    sim: &crate::sim::world::Simulation,
) -> bool {
    let control = sim.control_projection();
    let tracked_buildings = |owner| {
        sim.houses()
            .get(&owner)
            .is_some_and(|house| house.tracking().buildings() > 0)
    };
    if sim.session().has_custom_control_grants() {
        sim.houses()
            .order()
            .iter()
            .copied()
            .any(|owner| control.can_manage(owner) && tracked_buildings(owner))
    } else {
        control.local_command_house().is_some_and(tracked_buildings)
    }
}

/// Carry out a touch screen's quantity-menu choice (`input::cameo_menu`) on
/// `type_id`'s cameo, which must be on the shown strip (its left press reads
/// it).
// Its callers are the touch HUD and the original sidebar's touch controls,
// both Android's.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn apply_cameo_menu(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    type_id: &str,
    action: crate::app::input::cameo_menu::CameoMenuAction,
) {
    use crate::app::input::cameo_menu::{self, CameoMenuAction};
    use crate::sim::production::BuildQueueState;
    let category = cameo_menu::category(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, &match_state.sim_runtime),
        type_id,
    );
    let Some(category) = category else {
        return;
    };
    if !cameo_menu::offers(category, action, settings.shift_queue())
        || crate::app::input::campaign_input::is_locked(match_state)
    {
        return;
    }
    let play = |match_state: &MatchState, audio: &mut AppAudioRuntime, sounds: UiSounds| {
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sounds,
        );
    };
    let queue_states = |match_state: &MatchState| -> Vec<BuildQueueState> {
        let Some(type_iid) = local_interned(&match_state.sim_runtime, type_id) else {
            return Vec::new();
        };
        local_queue_view(
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
        )
        .into_iter()
        .filter(|item| item.type_id == type_iid)
        .map(|item| item.state)
        .collect()
    };
    // The touch HUD draws no sidebar, so its projection may not list the
    // type: then only the factory's own checks decide each copy.
    let buildable = match_state
        .match_presentation
        .sidebar_projection
        .view()
        .and_then(|view| view.items.iter().find(|item| item.type_id == type_id))
        .is_none_or(|item| !item.at_build_limit);
    match action {
        CameoMenuAction::Build(count) => {
            match_state.input.build_repeat.stop(type_id);
            // On a held build the press only resumes it, so all `count`
            // copies follow as PRODUCE events.
            let held = queue_states(match_state).contains(&BuildQueueState::Paused);
            cameo_menu_press(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                type_id,
            );
            let more = if held { count } else { count - 1 };
            if buildable && count > 1 && more > 0 {
                // Silently, as Shift-Click Batch Queue adds them.
                let mut sounds = UiSounds::default();
                super::commands::queue_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    type_id,
                    more,
                );
                play(match_state, audio, sounds);
            }
        }
        CameoMenuAction::Endless => {
            // The checked row turns the repeat off again, as a second Ctrl +
            // left click does, and builds nothing.
            if match_state.input.build_repeat.stop(type_id) {
                let mut sounds = UiSounds::default();
                sounds.push(UiSound::GuiBuild);
                play(match_state, audio, sounds);
                return;
            }
            if buildable {
                match_state.input.build_repeat.toggle(type_id);
            }
            // A held build goes on; an idle strip starts the first copy now,
            // and `build_repeat::top_up` keeps one more waiting.
            cameo_menu_press(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                type_id,
            );
        }
        CameoMenuAction::Hold => {
            match_state.input.build_repeat.stop(type_id);
            if queue_states(match_state).contains(&BuildQueueState::Building) {
                let mut sounds = UiSounds::default();
                super::commands::suspend_build(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    type_id,
                );
                sounds.push(UiSound::GuiBuild);
                play(match_state, audio, sounds);
                push_local_eva(&mut match_state.match_audio, sidebar_eva::EVA_ON_HOLD);
            }
        }
        CameoMenuAction::Cancel => {
            match_state.input.build_repeat.stop(type_id);
            let placing = match_state
                .input
                .targeting_mode
                .as_ref()
                .and_then(crate::app::types::TargetingMode::as_building_placement);
            if cameo_menu::cancel_drops_placement(placing, type_id) {
                match_state.input.cancel_building_placement();
            }
            if !queue_states(match_state).is_empty() {
                let mut sounds = UiSounds::default();
                super::commands::cancel_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    rules_source,
                    shell_rules,
                    strings,
                    &mut sounds,
                    settings,
                    type_id,
                    true,
                );
                sounds.push(UiSound::GuiBuild);
                play(match_state, audio, sounds);
                push_local_eva(&mut match_state.match_audio, sidebar_eva::EVA_CANCELED);
            }
        }
    }
}

/// The cameo's own left press for [`apply_cameo_menu`]: it builds, resumes
/// or places as a click does.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn cameo_menu_press(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    type_id: &str,
) {
    let at_build_limit = match_state
        .match_presentation
        .sidebar_projection
        .view()
        .and_then(|view| view.items.iter().find(|item| item.type_id == type_id))
        .is_some_and(|item| item.at_build_limit);
    apply_sidebar_action(
        platform,
        config,
        renderer,
        diag,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        audio,
        persistence,
        settings,
        SidebarAction::CameoPress {
            type_id: type_id.to_string(),
            right: false,
            shift: false,
            at_build_limit,
        },
    );
}
