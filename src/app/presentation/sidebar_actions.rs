//! Sidebar and production-bar presentation actions (`Layer::Presentation`):
//! wheel notches, build-strip scrolling, cameo presses, tab switches, ready
//! building placement, superweapon cameo presses, per-factory bar actions,
//! and the experimental left superweapon bar.

use winit::event::MouseButton;

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::commands::{
    cancel_build_by_type, preferred_command_owner, queue_build_by_type, suspend_build,
};
use crate::app::input::dispatch::{
    ORDINARY_SELECTION_VOICE_POLICY, apply_selection_mutation, is_alt_held, is_shift_held,
    mask_view_for_silo, queue_selection_snapshot_command, ready_tab_factory,
};
use crate::app::input::entity_pick::SelectionMutation;
use crate::app::input::sidebar_eva;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::sim::command::Command;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarTab;

/// The sidebar command one wheel notch resolves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelAction {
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
pub fn wheel_notch(delta_lines: f32) -> Option<WheelAction> {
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
pub fn sidebar_scroll_command(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    settings: &RetailOptionsProfile,
    action: WheelAction,
) {
    if match_state.is_input_locked() {
        return;
    }
    // VERA `PerFactoryQueues=yes`: a notch over the bottom bar scrolls it.
    let cursor = (match_state.input.cursor_x(), match_state.input.cursor_y());
    if match_state
        .match_presentation
        .sidebar_mut().per_factory_bar_mut()
        .wheel(cursor, action == WheelAction::SidebarDown)
    {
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
    let (x, y) = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
    )
    .point_to_layout(match_state.input.cursor_x(), match_state.input.cursor_y());
    let over = current_sidebar_view(&match_state.match_presentation).and_then(|view| {
        view.added_grids
            .iter()
            .find(|grid| grid.rect.contains(x, y))
            .copied()
    });
    if let Some(grid) = over {
        let scroll = match_state.match_presentation.sidebar_mut().added_grid_scroll_mut();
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
    let active_tab = presentation.sidebar().active_tab();
    presentation.sidebar_mut().projection_mut().model.queue_scroll(
        active_tab,
        action == WheelAction::SidebarDown,
        visible_rows,
        1,
    );
}

/// Look up a mobile unit cameo under layout coordinates `(x, y)` in `view`.
///
/// Observer strips, superweapons, and structure/defense cameos return `None`
/// so wheel notches over them keep scrolling the build strip.
fn hovered_unit_cameo(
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
        .object_in_category(item.queue_category.object_category(), &item.type_id)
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
pub fn sidebar_cameo_wheel(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    action: WheelAction,
) -> bool {
    // Wheel queue/cancel is not part of the first remote production slice.
    if match_state.sim_runtime.spatial_preview_active() { return false; }
    if !settings.scroll_wheel_queue()
        || match_state.is_input_locked()
        || crate::app::input::layout_edit::active(&match_state.match_presentation)
    {
        return false;
    }
    let (x, y) = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        frontend.screen,
        match_state.match_presentation.sidebar_layout_spec(),
    )
    .point_to_layout(match_state.input.cursor_x(), match_state.input.cursor_y());
    let Some((type_id, category, at_build_limit)) =
        current_sidebar_view(&match_state.match_presentation).and_then(|view| {
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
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
        match_state.as_view(),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    let type_iid = local_interned(&match_state.sim_runtime, &type_id);
    let own = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        match_state
            .match_presentation
            .sidebar_mut().projection_mut()
            .model
            .cameo_factory(
                sim,
                sim.interner().get(&owner)?,
                category.build_type(type_iid?),
            )
            .map(|factory| factory.cameo_state())
    });
    let request = type_iid.and_then(|id| {
        match_state
            .match_presentation
            .sidebar_mut().projection_mut()
            .model
            .cameo_request(category.build_type(id))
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
        match_state
            .input
            .build_repeat_mut()
            .stop(&type_id, category);
    }
    let mut sounds = UiSounds::default();
    if click.sound {
        sounds.push(UiSound::GuiBuild);
    }
    if let Some(line) = click.eva {
        push_local_eva(&mut match_state.match_audio, line);
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_eva_production_start(
            &mut ctx,
            strings,
            &mut sounds,
            line,
            &type_id,
        );
        if line == sidebar_eva::EVA_CANCELED && sidebar_eva::cancel_names_clicked_type(click.order)
        {
            crate::app::input::messages::post_eva_cancel(
                &mut ctx,
                strings,
                &mut sounds,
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
            .sidebar_mut().projection_mut()
            .model
            .record_cameo_click(
                &runtime.simulation,
                &runtime.resources.rules,
                owner,
                category.build_type(type_iid),
                click,
            );
        if own.is_none() && matches!(click.order, Some(sidebar_eva::CameoOrder::Abandon { .. })) {
            match_state
                .match_presentation
                .sidebar_mut().projection_mut()
                .model
                .clear_production_request(category.build_type(type_iid));
        }
    }
    match click.order {
        Some(sidebar_eva::CameoOrder::Produce) => {
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                shell_rules,
                settings,
            );
            queue_build_by_type(input, &mut bus, &mut sounds, &type_id, category, 1);
        }
        Some(sidebar_eva::CameoOrder::Abandon { all }) => {
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                shell_rules,
                settings,
            );
            cancel_build_by_type(input, &mut bus, &mut sounds, &type_id, category, all);
        }
        _ => {}
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
    true
}

/// The local player's queue of record, in queue order (empty without a sim).
pub(crate) fn local_queue_view(
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<crate::sim::production::QueueItemView> {
    crate::app::match_runtime::tactical_queries::local_queue_view_for(
        &match_state.sim_runtime,
        rules,
    )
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
    match_audio.push_local_eva(event);
}

/// The tab index the unit-tab key (R) selects. With the experimental six
/// tabs it cycles: the next enabled one of Vehicles (3), Aircraft (4) and
/// Naval (5) after the current one, `back` (Shift) going the other way, or
/// the first enabled one from any other tab. Otherwise the unit tab, 3.
pub fn unit_tab_cycle_index(
    match_state: PresentationMatch<'_>,
    settings: &RetailOptionsProfile,
    back: bool,
) -> i32 {
    const CYCLE: [(SidebarTab, i32); 3] = [
        (SidebarTab::Vehicle, 3),
        (SidebarTab::Aircraft, 4),
        (SidebarTab::Naval, 5),
    ];
    if !settings.effective_six_tabs() {
        return 3;
    }
    let projection = &match_state.match_presentation.sidebar().projection().model;
    let enabled = |tab: SidebarTab| projection.six_tab_has_entries(tab);
    let current = match_state.match_presentation.sidebar().active_tab();
    let Some(at) = CYCLE.iter().position(|&(tab, _)| tab == current) else {
        return CYCLE
            .iter()
            .find(|&&(tab, _)| enabled(tab))
            .map_or(3, |&(_, index)| index);
    };
    (1..CYCLE.len())
        .map(|step| {
            let i = if back {
                (at + CYCLE.len() - step) % CYCLE.len()
            } else {
                (at + step) % CYCLE.len()
            };
            CYCLE[i]
        })
        .find(|&(tab, _)| enabled(tab))
        .map_or(CYCLE[at].1, |(_, index)| index)
}

/// One `Set{Structure,Defense,Infantry,Unit}TabCommandClass::Execute`
/// (535D90/535E50/535F10/535FA0).
///
/// `StripClass::HasEntries` 6ABAC0 gates the switch: a strip with no retained
/// entry refuses the command outright, so the active tab does not move — VERA
/// reaches the same gate through the retained strip that also drives
/// `SidebarModel::selectable_tab`. Structures and Defense then run
/// their completed-building tail; a tab that is already active still runs it,
/// because native only skips the switch, not the tail.
pub fn select_sidebar_tab_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    _rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    index: i32,
) {
    if match_state.is_input_locked() {
        return;
    }
    // The experimental six tabs: 3, 4 and 5 are Vehicles, Aircraft and Naval.
    let tab = if settings.effective_six_tabs() && matches!(index, 3..=5) {
        let target = match index {
            3 => SidebarTab::Vehicle,
            4 => SidebarTab::Aircraft,
            5 => SidebarTab::Naval,
            _ => return,
        };
        let projection = &match_state.match_presentation.sidebar_mut().projection_mut().model;
        if !projection.six_tab_has_entries(target) {
            return;
        }
        target
    } else {
        let Some(tab) = match_state
            .match_presentation
            .sidebar_mut().projection_mut()
            .model
            .selectable_tab(index)
        else {
            return;
        };
        tab
    };
    match_state.match_presentation.sidebar_mut().set_active_tab(tab);
    if matches!(tab, SidebarTab::Building | SidebarTab::Defense) {
        place_ready_building_for_tab(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            shell_rules,
            strings,
            sounds,
            settings,
            tab,
        );
    }
}

/// The tail of the Structures and Defense tab commands: Building7342A0 and
/// Building7342B0 hand the tab's completed building to
/// `ObjectClass::FindFactory` 5F5C20 (0,0), with Ares (0,1)
/// ([`ready_tab_factory`]), and `HouseClass::Begin_Building_Placement`
/// 4FB840. Native registers exactly one such building per structure tab
/// (`BuildingClass::SetSidebarTabObject` 734250 by the type's BuildCat),
/// which is this owner's ready building for that tab. A client module's
/// `BeginPlacement` (RFC 0001 0.3.0) arms it the same way.
pub(crate) fn place_ready_building_for_tab(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: crate::app::presentation::world::PresentationFrontend<'_>,
    match_state: &mut crate::app::presentation::world::PresentationMatchMut<'_>,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    tab: SidebarTab,
) {
    if match_state.sim_runtime.spatial_preview_active() { return; }
    let Some(owner_name) = preferred_command_owner(match_state.sim_runtime) else {
        return;
    };
    let ready_target = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let Some(owner_id) = sim.interner().get(&owner_name) else {
            return;
        };
        match_state
            .match_presentation
            .sidebar_mut().projection_mut()
            .model
            .ready_building_for_tab(sim, owner_id, tab)
            .and_then(|(type_id, held)| {
                // Manual_Place4FB840 refuses a null factory; placement start
                // centres the foundation on it.
                let builder = ready_tab_factory(sim, rules, held)?;
                Some((
                    owner_id,
                    held,
                    builder,
                    sim.interner().resolve(type_id).to_string(),
                ))
            })
    };
    let Some((owner_id, held, builder, held_type)) = ready_target else {
        return;
    };
    if match_state
        .input
        .begin_building_placement(&held_type, held, owner_id)
    {
        centre_placement_on_factory(
            platform,
            renderer,
            frontend.screen,
            match_state,
            frontend.rules_source,
            shell_rules,
            settings,
            builder,
        );
        // ManualPlace4FB881 calls UnselectAll48DC90 only on entry.
        let mut ctx = match_state.selection_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
        let gadgets = match_state.match_presentation.sidebar_mut().gadgets_mut();
        gadgets.disable_cursor_modes();
    }
}

/// Placement start centres the foundation on the Cell of `factory`, the
/// product's `ObjectClass::FindFactory` (0, 0) (`0x005F5C20`) that
/// `HouseClass::Begin_Building_Placement @ 0x004FB840` was handed, at its
/// Location (`ObjectClass::Get_Cell_Packed @ 0x0041BEA0`, at `0x004FB8FE`).
fn centre_placement_on_factory(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::presentation::world::PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    factory: u64,
) {
    use crate::app::input::camera::update_building_placement_preview;
    use crate::app::match_runtime::sim_tick::FoundationCentre;
    let Some(cell) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let (entity, status) = sim.entities().get_with_status(factory)?;
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            None,
        );
        Some((
            crate::util::lepton::lepton_to_cell_packed(location.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(location.y) as u16,
        ))
    }) else {
        return;
    };
    let (input, world) = match_state.camera_mut();
    update_building_placement_preview(
        platform,
        renderer,
        screen,
        input,
        world,
        rules_source,
        shell_rules,
        settings,
        FoundationCentre::Cell(cell),
    );
}

/// Enter placement of `held`, a finished `held_type` building `owner_id`
/// holds, from `builder`: the ready cameo's arm after its builder search
/// ([`sidebar_cameo_press`]), which the per-factory bar's ready tile takes
/// too ([`place_ready_at_factory`]).
fn begin_ready_placement(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    held_type: &str,
    held: u64,
    owner_id: crate::sim::intern::InternedId,
    builder: u64,
) {
    // ManualPlace4FB852 refuses while any building placement is pending.
    if match_state
        .input
        .begin_building_placement(held_type, held, owner_id)
    {
        centre_placement_on_factory(
            platform,
            renderer,
            frontend.screen,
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
        let mut ctx = match_state.selection_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
        let gadgets = match_state.match_presentation.sidebar_mut().gadgets_mut();
        gadgets.disable_cursor_modes();
    }
}

/// VERA `PerFactoryQueues=yes`: a click on the bottom bar's ready tile places
/// the building `yard` holds in its `category` slot, as a click on its ready
/// cameo does. Nothing happens where that cameo's builder search finds no
/// builder.
fn place_ready_at_factory(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    yard: u64,
    category: crate::sim::production::ProductionCategory,
) {
    let target = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let owner_id = sim.interner().get(&owner)?;
        let view = sim
            .production()
            .factories()
            .player_building_view(yard, category)?;
        let object = view.complete_object()?;
        let held = object.entity_id?;
        let builder = crate::sim::production::ready_cameo_factory(sim, rules, held).flatten()?;
        Some((
            owner_id,
            held,
            sim.interner().resolve(object.type_id).to_string(),
            builder,
        ))
    });
    if let Some((owner_id, held, held_type, builder)) = target {
        begin_ready_placement(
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
            &held_type,
            held,
            owner_id,
            builder,
        );
    }
}

/// VERA `PerFactoryQueues=yes`: a click on the bottom production bar changes
/// the map selection, the only owner of what the bar shows, centres the
/// camera on a factory, or places a ready structure from its yard.
pub fn per_factory_bar_action(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    action: crate::ui::per_factory::BarAction,
) {
    use crate::ui::per_factory::BarAction;
    let select = |clear: bool, deselect: Vec<u64>, select: Vec<u64>| SelectionMutation {
        clear,
        deselect,
        select,
        ..Default::default()
    };
    let (mutation, jump) = match action {
        BarAction::BackToAll(factories) => (select(false, factories, Vec::new()), false),
        BarAction::SelectOnly(building) => (select(true, Vec::new(), vec![building]), false),
        BarAction::Add(building) => (select(false, Vec::new(), vec![building]), false),
        BarAction::Deselect(building) => (select(false, vec![building], Vec::new()), false),
        BarAction::Jump(building) => (select(true, Vec::new(), vec![building]), true),
        BarAction::Place(yard, category) => {
            place_ready_at_factory(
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
                yard,
                category,
            );
            return;
        }
    };
    let mut ctx = match_state.selection_ctx(
        platform,
        renderer,
        diag,
        frontend,
        shell_rules,
        settings,
    );
    apply_selection_mutation(
        &mut ctx,
        sounds,
        mutation,
        ORDINARY_SELECTION_VOICE_POLICY,
    );
    // A double click: the CenterView move onto the one factory now selected.
    if jump {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::center_view_on_selection(
            platform,
            renderer,
            frontend.screen,
            input,
            world,
            rules_source,
            shell_rules,
            settings,
        );
    }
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
pub fn sidebar_cameo_press(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    type_id: &str,
    category: crate::sim::production::ProductionCategory,
    press: sidebar_eva::CameoPress,
    at_build_limit: bool,
    shift: bool,
    endless: bool,
) {
    if match_state.sim_runtime.spatial_preview_active() {
        // Real sidebar left click, no local Factory lookup or prediction.
        // A Ready cameo captures the *remote* held ID; no local Factory
        // lookup or fake held actor. Other clicks retain the v1 limits.
        if press == sidebar_eva::CameoPress::Left && !shift && !endless {
            if let Some(product) = match_state.sim_runtime.spatial_sidebar_header()
                .and_then(|header| header.ready_building_product(type_id, category))
            {
                let owner = match_state.sim_runtime.runtime().and_then(|rt|
                    rt.simulation.session().current_house());
                if let Some(owner) = owner {
                    if match_state.input.begin_building_placement(type_id, product.0, owner) {
                        let mut ctx = match_state.selection_ctx(
                            platform, renderer, diag, frontend, shell_rules, settings,
                        );
                        queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
                        match_state.match_presentation.sidebar_mut().gadgets_mut().disable_cursor_modes();
                        log::info!("spatial ready placement armed: type={type_id} product={}", product.0);
                    }
                }
                return;
            }
            if let Err(error) = match_state.sim_runtime.submit_spatial_build(type_id, category) {
                log::info!("spatial sidebar build refused: {error}");
            }
        }
        return;
    }
    let Some(category) = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    )
    .and_then(|rules| rules.object_in_category(category.object_category(), type_id))
    .map(crate::sim::production::category_for_object) else {
        return;
    };
    let queue = local_queue_view(
        match_state.as_view(),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    let type_iid = local_interned(&match_state.sim_runtime, type_id);
    let per_factory_queues = crate::app::input::per_factory::is_enabled(&match_state.sim_runtime);
    let linked_factory = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        let owner_id = sim.interner().get(&owner)?;
        let tid = type_iid?;
        if per_factory_queues {
            let scope = crate::app::input::per_factory::command_scope(
                &match_state.sim_runtime,
                &match_state.input,
                category,
            );
            let mut best: Option<(
                crate::sim::production::BuildQueueState,
                Option<(crate::sim::intern::InternedId, u64)>,
                u16,
            )> = None;
            for (bid, factory) in sim
                .production()
                .factories()
                .player_building_factories(owner_id, category)
            {
                if !scope.is_empty() && scope.binary_search(&bid).is_err() {
                    continue;
                }
                let view = factory.view();
                if view.object.is_none_or(|o| o.type_id != tid) {
                    continue;
                }
                let state = view.cameo_state();
                let complete = view
                    .complete_object()
                    .and_then(|object| object.entity_id.map(|held| (object.type_id, held)));
                let rank = match state {
                    crate::sim::production::BuildQueueState::Done => 10_000,
                    crate::sim::production::BuildQueueState::Building => 5_000 + view.progress,
                    crate::sim::production::BuildQueueState::Paused => 1_000 + view.progress,
                    crate::sim::production::BuildQueueState::Queued => view.progress,
                };
                if best
                    .as_ref()
                    .is_none_or(|(_, _, prev_rank)| rank > *prev_rank)
                {
                    best = Some((state, complete, rank));
                }
            }
            return best.map(|(s, c, _)| (s, c));
        }
        match_state
            .match_presentation
            .sidebar_mut().projection_mut()
            .model
            .cameo_factory(sim, owner_id, category.build_type(tid))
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
    let building_production_queue = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    )
    .is_some_and(|rules| rules.general.building_production_queue);
    // VERA `PerFactoryQueues=yes`: a structure click stays allowed while a
    // Construction Yard in the order's scope is idle.
    let per_factory_has_idle_structure =
        per_factory_queues && sidebar_eva::is_structure_strip(category) && {
            let slots = crate::app::input::per_factory::factory_slots(&match_state.sim_runtime);
            let scope = crate::app::input::per_factory::command_scope(
                &match_state.sim_runtime,
                &match_state.input,
                category,
            );
            slots.iter().any(|slot| {
                slot.queue_category == category
                    && slot.active_type_id.is_none()
                    && (scope.is_empty() || scope.binary_search(&slot.building_id).is_ok())
            })
        };
    let click = sidebar_eva::cameo_click_with_queue(
        &queue,
        category,
        type_iid,
        own_for_repeat,
        type_iid.and_then(|type_id| {
            match_state
                .match_presentation
                .sidebar_mut().projection_mut()
                .model
                .cameo_request(category.build_type(type_id))
        }),
        press,
        at_build_limit,
        building_production_queue || per_factory_has_idle_structure,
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
        && match_state.input.endless_build_requested(endless)
        && crate::app::input::build_repeat::repeats(category);
    // VERA `PerFactoryQueues=yes`: a repeat keeps the scope selected now.
    let repeat_scope = crate::app::input::per_factory::scoped_orders(&match_state.sim_runtime)
        .then(|| {
            crate::app::input::per_factory::command_scope(
                &match_state.sim_runtime,
                &match_state.input,
                category,
            )
        });
    let repeat = match_state.input.build_repeat_mut();
    if ctrl_repeat && repeat.stop(type_id, category) {
        sounds.push(UiSound::GuiBuild);
        return;
    }
    match click.order {
        Some(sidebar_eva::CameoOrder::Produce) if ctrl_repeat => {
            repeat.toggle(type_id, category, repeat_scope);
        }
        Some(sidebar_eva::CameoOrder::Abandon { .. }) => {
            repeat.stop(type_id, category);
        }
        _ if click.then_abandon.is_some() => {
            repeat.stop(type_id, category);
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
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        // Accessibility: `EVA_Building` / `EVA_Training` / `EVA_Canceled`
        // name no object, but the clicked cameo's type key is right here.
        // Other click lines (hold, refusal, target select) post nothing.
        crate::app::input::messages::post_eva_production_start(
            &mut ctx,
            strings,
            sounds,
            line,
            type_id,
        );
        // A single ABANDON removed exactly this cameo's build. ABANDON_ALL
        // removed a set the voice does not name either, so it names nothing.
        if line == sidebar_eva::EVA_CANCELED && sidebar_eva::cancel_names_clicked_type(click.order)
        {
            crate::app::input::messages::post_eva_cancel(
                &mut ctx,
                strings,
                sounds,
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
            .sidebar_mut().projection_mut()
            .model
            .record_cameo_click(
                &runtime.simulation,
                &runtime.resources.rules,
                owner,
                category.build_type(type_id),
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
                match_state.sim_runtime.rules(),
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
                            match_state.sim_runtime.rules(),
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
                    let (input, _, mut bus) = match_state.input_command_bus(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        shell_rules,
                        settings,
                    );
                    for queued in &jumped {
                        cancel_build_by_type(input, &mut bus, sounds, queued, category, false);
                    }
                    queue_build_by_type(input, &mut bus, sounds, type_id, category, copies);
                    for queued in &jumped {
                        queue_build_by_type(input, &mut bus, sounds, queued, category, 1);
                    }
                }
                None => {
                    let (input, _, mut bus) = match_state.input_command_bus(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        shell_rules,
                        settings,
                    );
                    queue_build_by_type(input, &mut bus, sounds, type_id, category, repeat);
                }
            }
        }
        Some(sidebar_eva::CameoOrder::Suspend) => {
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                shell_rules,
                settings,
            );
            suspend_build(input, &mut bus, sounds, type_id, category);
            // Select6AB1D4 plays GUIBuildSound again before this ABANDON.
            if let Some(all) = click.then_abandon {
                sounds.push(UiSound::GuiBuild);
                cancel_build_by_type(input, &mut bus, sounds, type_id, category, all);
            }
        }
        Some(sidebar_eva::CameoOrder::Abandon { all }) => {
            let (input, _, mut bus) = match_state.input_command_bus(
                platform,
                renderer,
                diag,
                frontend,
                shell_rules,
                settings,
            );
            cancel_build_by_type(input, &mut bus, sounds, type_id, category, all);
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
                        sim.entities().get(held)?.category().is_structure(),
                        builder,
                    ))
                });
            let Some((owner_id, held, held_type, is_building, builder)) = ready_target else {
                return;
            };
            let Some(builder) = builder else {
                {
                    let (input, _, mut bus) = match_state.input_command_bus(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        shell_rules,
                        settings,
                    );
                    cancel_build_by_type(input, &mut bus, sounds, type_id, category, false);
                }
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
                        rules.object_in_category(category.object_category(), type_id)?,
                    )?;
                    selection.type_index = -1;
                    //6AB3D9 reads the clicked type's Naval; EBP retains its
                    //type RTTI.6AB3F4 instead takes the House from the product.
                    let product_owner = sim.entities().get(held)?.owner();
                    let record = sim.encode_place_record(product_owner, selection, (0, 0))?;
                    Some((sim.interner().resolve(product_owner).to_owned(), record))
                });
                if let Some((owner, record)) = issued {
                    match_state.schedule_command(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        shell_rules,
                        sounds,
                        settings,
                        &owner,
                        Command::SynchronizedRecord { record },
                    );
                }
                return;
            }
            begin_ready_placement(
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
                &held_type,
                held,
                owner_id,
                builder,
            );
        }
    }
}

/// A superweapon cameo press. Phobos's `FireTacticalSW` keys call
/// `LaunchSuper` without the `GUIBuildSound` its button's `Action` plays, so
/// they pass `gui_sound: false`.
pub fn press_super_weapon(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    section: &str,
    right: bool,
    gui_sound: bool,
) {
    press_super_weapon_slot(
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
        section,
        None,
        right,
        gui_sound,
    );
}

/// A superweapon cameo press optionally scoped to a specific silo building id
/// (used by the experimental Left Support Powers bar's 1-building-1-slot grid).
pub(crate) fn press_super_weapon_slot(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    section: &str,
    building_id: Option<u64>,
    right: bool,
    gui_sound: bool,
) {
    let ares = crate::app::shell_rules::active_rules(
        rules_source,
        shell_rules,
        match_state.sim_runtime.rules(),
    )
    .is_some_and(crate::rules::ruleset::RuleSet::ares_form);
    let selection = (|| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let owner = sim.control_projection().local_command_house()?;
        let type_id = sim.interner().get(section)?;
        let mut view = crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner)
            .into_iter()
            .find(|view| view.type_id == type_id)?;
        if !right {
            mask_view_for_silo(&mut view, building_id, ares);
        }
        Some((view, rules.super_weapon(section)?.action.clone()))
    })();
    let click = crate::app::input::superweapon_cameo::press(
        &mut match_state.input,
        match_state.match_presentation.sidebar_mut().gadgets_mut(),
        selection.as_ref().map(|(view, _)| view),
        selection.as_ref().and_then(|(_, action)| action.as_deref()),
        right,
    );
    if gui_sound && click.gui_sound() {
        sounds.push(UiSound::GuiBuild);
    }
    match click {
        crate::app::input::superweapon_cameo::SuperWeaponClick::Refused
            if selection.as_ref().is_some_and(|(view, _)| {
                if ares {
                    view.ares_refusal
                        == Some(crate::sim::superweapon::AresCameoRefusal::InsufficientFunds)
                } else {
                    view.can_fire && !view.can_afford
                }
            }) =>
        {
            let cue = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .and_then(|rules| {
                rules
                    .super_weapon(section)
                    .map(|sw| crate::sim::superweapon::financial_type(rules, sw))
            })
            .and_then(|sw| sw.insufficient_funds_eva.clone());
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        crate::app::input::superweapon_cameo::SuperWeaponClick::Target => {
            match_state
                .input
                .armed_super_weapon_building_mut()
                .arm(section, building_id);
            let mut ctx = match_state.selection_ctx(
                platform,
                renderer,
                diag,
                frontend,
                shell_rules,
                settings,
            );
            queue_selection_snapshot_command(&mut ctx, sounds, Vec::new(), false);
            // When the Rules were read the Ares way (`RuleSet::ares_form`),
            // Ares 10034D60 (hook 6AAF9D) plays the type's EVA.SelectTarget,
            // whose constructor default is the stock literal.
            let cue = if ares {
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                )
                .and_then(|rules| rules.super_weapon(section))
                .and_then(|sw| sw.select_target_eva.clone())
            } else {
                Some(sidebar_eva::EVA_SELECT_TARGET.to_owned())
            };
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        crate::app::input::superweapon_cameo::SuperWeaponClick::Launch(sw_type_id) => {
            match_state.input.armed_super_weapon_building_mut().clear();
            if let Some(owner) = preferred_command_owner(&match_state.sim_runtime) {
                crate::app::input::commands::queue_super_weapon_click_from_building(
                    &mut match_state.sim_runtime,
                    &match_state.match_diagnostics,
                    match_state.live_network,
                    &owner,
                    sw_type_id,
                    building_id,
                    (0, 0),
                );
            }
        }
        _ => {
            if right {
                match_state.input.armed_super_weapon_building_mut().clear();
            }
        }
    }
    if ares
        && click == crate::app::input::superweapon_cameo::SuperWeaponClick::Refused
        && let Some(refusal) = selection.as_ref().and_then(|(view, _)| view.ares_refusal)
    {
        // 10034DA0: CanFire's refusal plays EVA.Impatient (default -1).
        if refusal == crate::sim::superweapon::AresCameoRefusal::NotReady
            && let Some(cue) = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            )
            .and_then(|rules| rules.super_weapon(section))
            .and_then(|sw| sw.impatient_eva.clone())
        {
            push_local_eva(&mut match_state.match_audio, &cue);
        }
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_ares_superweapon_refusal(
            &mut ctx,
            strings,
            sounds,
            section,
            refusal,
        );
    }
}

/// Handle pointer button press/release over the experimental Left Support
/// Powers & Superweapons sidebar. Returns `true` when the event was consumed
/// so it never falls through to the battlefield.
pub fn handle_left_sw_bar_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    settings: &RetailOptionsProfile,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if !pressed
        || platform.capture.map_picture()
        || platform.capture.running()
        || !settings.effective_left_sw_bar()
        || match_state
            .match_presentation
            .sidebar().projection()
            .view()
            .is_none()
    {
        return false;
    }
    let x = match_state.input.cursor_x();
    let y = match_state.input.cursor_y();
    let Some(hit) = match_state.match_presentation.sidebar_mut().left_sw_bar_mut().hit_test(x, y) else {
        return false;
    };
    let mut sounds = UiSounds::default();
    match hit {
        crate::ui::left_sw_bar::LeftSwBarHit::ToggleCollapse => {
            if button == MouseButton::Left {
                match_state.match_presentation.sidebar_mut().left_sw_bar_mut().toggle_expanded();
                sounds.push(UiSound::GuiMainButton);
            }
        }
        crate::ui::left_sw_bar::LeftSwBarHit::ClickSlot { slot_index } => {
            let slot_target = match_state
                .match_presentation
                .sidebar_mut().left_sw_bar_mut()
                .entry(slot_index)
                .map(|entry| (entry.type_id.clone(), entry.building_id));
            if let Some((section, building_id)) = slot_target
                && matches!(button, MouseButton::Left | MouseButton::Right)
            {
                let right = button == MouseButton::Right;
                press_super_weapon_slot(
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
                    if right { None } else { building_id },
                    right,
                    true,
                );
            }
        }
        crate::ui::left_sw_bar::LeftSwBarHit::PanelBackground => {}
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        process_assets.audio_catalog(),
        sfx_player,
        sounds,
    );
    true
}

#[cfg(all(test, tests_app_presentation))]
mod wheel_tests {
    use super::{WheelAction, hovered_unit_cameo, wheel_action, wheel_notch};

    /// One notch is one row, whichever way it turns and however large the OS
    /// reports the delta. gamemd tests only the sign of the wheel delta and then
    /// executes a command that moves the strip by exactly one.
    #[test]
    fn magnitude_never_scales_the_step() {
        for up in [0.5_f32, 1.0, 3.0, 120.0] {
            assert_eq!(wheel_action(up), WheelAction::SidebarUp, "delta {up}");
        }
        for down in [-0.5_f32, -1.0, -3.0, -120.0] {
            assert_eq!(wheel_action(down), WheelAction::SidebarDown, "delta {down}");
        }
    }

    /// The native sign test maps zero to up; the Winit adapter filters
    /// zero-motion events before that mapping.
    #[test]
    fn native_sign_test_maps_zero_to_up() {
        assert_eq!(wheel_action(0.0), WheelAction::SidebarUp);
    }

    #[test]
    fn zero_motion_events_issue_no_command() {
        assert_eq!(wheel_notch(0.0), None);
        assert_eq!(wheel_notch(-0.0), None);
        assert_eq!(wheel_notch(-1.0), Some(WheelAction::SidebarDown));
    }

    #[test]
    fn hovered_unit_cameo_matches_mobile_units_only() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::object_type::ObjectCategory;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::intern::StringInterner;
        use crate::sim::production::{BuildOption, ProductionCategory};
        use crate::ui::sidebar::cameo_order::CameoStrips;
        use crate::ui::sidebar::{
            ObserverEntry, SidebarChromeLayoutSpec, SidebarFrame, SidebarTab,
            build_sidebar_view_with_spec, gadget_flash::SidebarGadgetState,
        };

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n1=GAPILL\n\
             [InfantryTypes]\n0=E1\n\
             [VehicleTypes]\n0=MTNK\n1=DEST\n\
             [AircraftTypes]\n0=ORCA\n\
             [GAPOWR]\nCost=800\nBuildCat=Power\n\
             [GAPILL]\nCost=500\nBuildCat=Combat\n\
             [E1]\nCost=200\n\
             [MTNK]\nCost=700\n\
             [DEST]\nCost=1000\nNaval=yes\n\
             [ORCA]\nCost=1200\n",
        ))
        .expect("parse minimal rules");

        let mut interner = StringInterner::new();
        let make_option = |interner: &mut StringInterner,
                           type_id: &str,
                           object_category: ObjectCategory,
                           queue_category: ProductionCategory,
                           at_build_limit: bool| {
            BuildOption {
                type_id: interner.intern(type_id),
                cost: 100,
                object_category,
                queue_category,
                enabled: true,
                at_build_limit,
                reason: None,
            }
        };

        let unit_options = [
            make_option(
                &mut interner,
                "E1",
                ObjectCategory::Infantry,
                ProductionCategory::Infantry,
                false,
            ),
            make_option(
                &mut interner,
                "MTNK",
                ObjectCategory::Vehicle,
                ProductionCategory::Vehicle,
                false,
            ),
            make_option(
                &mut interner,
                "DEST",
                ObjectCategory::Vehicle,
                ProductionCategory::Ship,
                true,
            ),
            make_option(
                &mut interner,
                "ORCA",
                ObjectCategory::Aircraft,
                ProductionCategory::Aircraft,
                false,
            ),
        ];
        let structure_options = [
            make_option(
                &mut interner,
                "GAPOWR",
                ObjectCategory::Building,
                ProductionCategory::Building,
                false,
            ),
            make_option(
                &mut interner,
                "GAPILL",
                ObjectCategory::Building,
                ProductionCategory::Defense,
                false,
            ),
        ];
        let gadget = SidebarGadgetState::default();
        let make_view = |tab: SidebarTab, options: &[BuildOption]| {
            let cameos = CameoStrips::layout_fixture(options, &[], &[]);
            build_sidebar_view_with_spec(
                SidebarChromeLayoutSpec::stock(),
                SidebarFrame::native(1024, 768),
                tab,
                5000,
                100,
                0,
                None,
                &[],
                options,
                &[],
                None,
                Some(&interner),
                &[],
                &gadget,
                None,
                None,
                None,
                None,
                [None; 2],
                &cameos,
            )
        };
        for (tab, expected_id, expected_cat, expected_limit) in [
            (
                SidebarTab::Infantry,
                "E1",
                ProductionCategory::Infantry,
                false,
            ),
            (
                SidebarTab::Vehicle,
                "MTNK",
                ProductionCategory::Vehicle,
                false,
            ),
            (SidebarTab::Vehicle, "DEST", ProductionCategory::Ship, true),
            (
                SidebarTab::Vehicle,
                "ORCA",
                ProductionCategory::Aircraft,
                false,
            ),
        ] {
            let mut view = make_view(tab, &unit_options);
            let item = view
                .items
                .iter_mut()
                .find(|item| item.type_id == expected_id)
                .expect("unit cameo visible");
            item.at_build_limit = expected_limit;
            let cx = item.rect.x + item.rect.w * 0.5;
            let cy = item.rect.y + item.rect.h * 0.5;

            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                Some((expected_id.to_string(), expected_cat, expected_limit)),
                "mobile cameo {expected_id} should match"
            );
            // Outside cameo rect falls back to strip scrolling.
            assert_eq!(hovered_unit_cameo(&view, &rules, 0.0, 0.0), None);

            // Observer strip suppresses cameo wheel queuing.
            view.observer = Some(vec![ObserverEntry {
                origin: [0.0, 0.0],
                side: 0,
                country: 0,
                name: "Obs".to_string(),
                rgb: [255, 255, 255],
                lines: Vec::new(),
            }]);
            assert_eq!(hovered_unit_cameo(&view, &rules, cx, cy), None);
        }

        // Building, Defense, and Superweapon cameos return None so strip scrolling still works.
        for (tab, type_id) in [
            (SidebarTab::Building, "GAPOWR"),
            (SidebarTab::Defense, "GAPILL"),
        ] {
            let mut view = make_view(tab, &structure_options);
            let idx = view
                .items
                .iter()
                .position(|item| item.type_id == type_id)
                .expect("structure cameo visible");
            let rect = view.items[idx].rect;
            let cx = rect.x + rect.w * 0.5;
            let cy = rect.y + rect.h * 0.5;
            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                None,
                "structure cameo {type_id} should keep strip scrolling"
            );

            view.items[idx].is_superweapon = true;
            assert_eq!(
                hovered_unit_cameo(&view, &rules, cx, cy),
                None,
                "superweapon cameo should keep strip scrolling"
            );
        }
    }
}
