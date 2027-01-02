//! Tooltip service driver (study S1): the ONLY wall-clock reader for tooltip
//! timing. Feeds cursor moves + button kills into `ui::tooltips`, re-syncs the
//! in-game sidebar/cameo region set per frame, and builds the in-game tooltip
//! draw instances. Pregame shell status lines use their dialog hover state
//! directly because they are not the delayed native tooltip mechanism.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::chrome_input::{
    ID_DIPLOMACY, ID_OPTIONS, ID_SCROLL_DOWN, ID_SCROLL_UP, ID_TAB_BASE,
};
use crate::app::input::cursor::CursorVisibility;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_render::{current_sidebar_side, current_sidebar_view};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::text_hud::{self, TextHud};
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::assets::csf_file::{CsfArg, format_csf};
use crate::map::entities::EntityCategory;
use crate::render::batch::SpriteInstance;
use crate::sim::game_entity::GameEntityRuntime;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarView;
use crate::ui::tooltips::{TipRect, TipRegion, TooltipService};

/// In-game tip ids mirror the gamemd id space: button ids as-is, cameo slots
/// at 1000+.
pub(crate) const CAMEO_TIP_ID_BASE: u32 = 1000;
const ID_TACTICAL_TIP: u32 = 500;

/// Phobos left superweapon sidebar cameo tips, one id per visible slot. Kept
/// clear of the right sidebar's cameo range.
pub(crate) const SW_SIDEBAR_TIP_ID_BASE: u32 = 2000;

/// Experimental Left Support Powers bar cameo tips, one id per visible slot
/// (`2500+`), plus silent blockers for the panel background (`2499`) and the
/// collapse tab / edge pill (`2498`) so units hidden behind the bar never pop
/// up battlefield tooltips.
pub(crate) const LEFT_SW_BAR_TOGGLE_TIP_ID: u32 = 2498;
pub(crate) const LEFT_SW_BAR_PANEL_TIP_ID: u32 = 2499;
pub(crate) const LEFT_SW_BAR_TIP_ID_BASE: u32 = 2500;

/// CSF label carrying the cameo tooltip money format. Retail English value is
/// `"%s $%d"` — name, space, currency sign, cost.
///
/// gamemd has a second branch that would use `TXT_MONEY_FORMAT_1` (`"$%d"`,
/// cost only), selected by a global flag. That flag is dead in stock YR: it
/// has exactly two read sites (the cameo tooltip and the cameo status text)
/// and no write site anywhere in the image, and its stored value is 0. The
/// cost-only form is therefore unreachable and is deliberately not modelled.
const CAMEO_TIP_MONEY_FORMAT: &str = "TXT_MONEY_FORMAT_2";

/// CSF labels for the sidebar gadget tips. gamemd dispatches these by the same
/// gadget ids we use (`chrome_input::ID_*`), passing the label in ECX; the
/// numbers previously mistaken for CSF ids at these call sites are the
/// engine's `__LINE__` values.
const TIP_LABEL_SCROLL_UP: &str = "Tip:ScrollUp";
const TIP_LABEL_SCROLL_DOWN: &str = "Tip:ScrollDown";
const TIP_LABELS_TAB: [&str; 6] = [
    "Tip:Tab1",
    "Tip:Tab2",
    "Tip:Tab3",
    "Tip:Tab4",
    "VERA:TipTabAircraft",
    "VERA:TipTabNaval",
];
/// CSF label for the parenthesised suffix on a disabled tab/scroll tip.
const TIP_LABEL_DISABLED: &str = "Tip:Disabled";
/// Suffix shape for a disabled tab/scroll tip. Unlike the words, this format
/// is a wide literal compiled into the engine rather than a table entry, so it
/// is not localizable and is reproduced here.
const TIP_DISABLED_FORMAT: &str = "%s\n(%s)";

/// Tip id gamemd uses for the sidebar power meter. It is asked before the
/// sidebar gadget ids, so the region is registered first.
pub(crate) const ID_POWER_TIP: u32 = 999;
/// CSF label for the power readout. Retail English is
/// `"Power = %d\nDrain = %d"`.
const TIP_LABEL_POWER_DRAIN: &str = "TXT_POWER_DRAIN";

const TIP_LABEL_SHADOW: &str = "TXT_SHADOW";

/// Popup outline weight. gamemd draws the tip as a 1 px frame in the tip's own
/// text colour around the black fill; captured from the retail client at the
/// cameo tooltip (frame RGB equals the glyph RGB, one pixel wide on all four
/// sides of an 86x38 box).
pub(crate) const TIP_BORDER_PX: f32 = 1.0;
/// Popup box size = measured text plus this much in **total** (not per side):
/// positioning pass `0x00478C46..0x00478C49` adds 4 width and 3 height.
pub(crate) const TIP_BOX_PAD: [f32; 2] = [4.0, 3.0];
/// Draw pass `0x00478F2D..0x00478F30` pads the frame separately from positioning.
pub(crate) const TIP_DRAW_PAD: [f32; 2] = [8.0, 4.0];
/// `0x00479024..0x00479029`: text starts at x+4/y+2, not x+2/y+4.
pub(crate) const TIP_TEXT_INSET: [f32; 2] = [4.0, 2.0];

pub fn now_ms(diag: &DiagnosticsState, match_state: PresentationMatch<'_>) -> u64 {
    match_state
        .match_diagnostics
        .presentation_now_ms(diag, match_state.sim_runtime)
}

/// CursorMoved feed (all screens).
pub fn on_mouse_move(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) {
    let now = now_ms(diag, match_state.as_view());
    if match_state.paused() || frontend.keyboard_dialog_open {
        match_state.match_presentation.tooltips_mut().on_button(now);
        return;
    }
    let (x, y) = match_state.input.cursor_px();
    let in_game = *frontend.screen == GameScreen::InGame;
    if in_game && match_state.input.cursor_coordinates_enabled() {
        // Native724200 resolves the current region/text at the mouse move,
        // including ordinary sidebar tips while the coordinate toggle is on.
        sync_in_game_regions(
            platform,
            config,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            settings,
            TextDemand::At(x, y),
        );
        match_state
            .match_presentation
            .tooltips_mut()
            .on_mouse_move_immediate(x, y, now);
    } else {
        // A zero delay (a highlighted cameo) takes the same immediate path:
        // the region the move enters shows its text resolved at the move.
        if in_game && match_state.match_presentation.tooltips().shows_on_move() {
            sync_in_game_regions(
                platform,
                config,
                renderer,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                settings,
                TextDemand::At(x, y),
            );
        }
        let tips = match_state.match_presentation.tooltips_mut();
        tips.on_mouse_move(x, y, now);
    }
}

/// Which regions' text a sync resolves. The service reads only the visible
/// tip's text and, at a show, that of the region it hits, so the rest stays
/// empty: no pick or CSF format runs for a tip nobody reads.
#[derive(Clone, Copy)]
enum TextDemand {
    /// The per-frame pump at this time ([`TooltipService::pass_reads_text`]).
    Pass(u64),
    /// A move that shows at once at this cursor point, and the visible tip.
    At(i32, i32),
}

impl TextDemand {
    fn reads(self, tips: &TooltipService, id: u32, rect: TipRect) -> bool {
        match self {
            Self::Pass(now_ms) => tips.pass_reads_text(id, rect, now_ms),
            Self::At(x, y) => {
                rect.contains_inclusive(x, y) || tips.active().is_some_and(|tip| tip.id == id)
            }
        }
    }
}

/// MouseInput feed — ANY button, press or release, kills tip + timer.
pub fn on_button_event(diag: &DiagnosticsState, match_state: &mut PresentationMatchMut<'_>) {
    let now = now_ms(diag, match_state.as_view());
    match_state.match_presentation.tooltips_mut().on_button(now);
}

/// Per-frame update: refresh regions for the live in-game surface, then pump
/// the delayed-tooltip timer.
pub fn update(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> u64 {
    let now = now_ms(diag, match_state.as_view());
    if *frontend.screen == GameScreen::InGame
        && !match_state.paused()
        && !frontend.keyboard_dialog_open
    {
        sync_in_game_regions(
            platform,
            config,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            settings,
            TextDemand::Pass(now),
        );
    } else {
        match_state
            .match_presentation
            .tooltips_mut()
            .sync_regions(&[]);
    }
    match_state.match_presentation.tooltips_mut().poll(now);
    now
}

/// A sidebar rect, in the sidebar's layout space, as a tip region in frame
/// pixels, where the cursor and the drawn tip are.
fn tip_rect(frame: crate::ui::sidebar::SidebarFrame, r: crate::ui::sidebar::Rect) -> TipRect {
    let [x, y, w, h] = frame.rect_to_frame_px(r);
    TipRect::new(x, y, w, h)
}

/// Display4AE580..4AE5FD: CursorCheat formats the signed plane XYZ /256;
/// otherwise that same ProcessClickCoords output goes through Map565730,
/// then direct Cell12C&8, before any object/picker text.
/// Isolated lookup preserves Dummy identity/flags without stamping canonical
/// simulation coordinates from presentation. No RNG/timer/detach here.
fn tactical_cell_tip_text(
    fog: &crate::sim::vision::FogState,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    viewer: crate::sim::intern::InternedId,
    world: (f32, f32),
    cursor_coordinates: bool,
    localize: impl FnOnce(&str) -> String,
) -> Option<String> {
    let point = crate::map::terrain::screen_to_plane_leptons(world.0, world.1);
    if cursor_coordinates {
        return Some(format!("({},{})", point.x / 256, point.y / 256));
    }
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    let cell = cells.lookup_world(point.x, point.y);
    if crate::sim::vision::cell_ground_mapped(fog, terrain, viewer, cell) {
        None
    } else {
        Some(localize(TIP_LABEL_SHADOW))
    }
}

/// Display4AE4F0's tactical region text. World is in projected world pixels,
/// shared with the ordinary tactical pointer picker. Source:
/// `python -m tools.native_inspect disasm 0x4AE4F0 --bytes 0x1B5`.
#[cfg(test)]
fn tactical_world_tip_text(
    view: crate::sim::runtime::SimView<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    world: (f32, f32),
    cursor_coordinates: bool,
) -> String {
    let source = crate::app::input::entity_pick::PresentedWorld {
        sim: view.simulation(),
        rules: Some(rules),
        translucent_viewer: None,
        painted_anchors: None,
        high_terrain: crate::render::locomotor_visual::HighTerrainLift::Native,
    };
    let frame =
        crate::app::presentation::frame::PresentationFrame::of_test(view.simulation(), rules);
    tactical_world_tip_text_for_viewer(view, source, csf, world, cursor_coordinates, Some(&frame))
}

fn tactical_world_tip_text_for_viewer(
    view: crate::sim::runtime::SimView<'_>,
    source: crate::app::input::entity_pick::PresentedWorld<'_>,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    world: (f32, f32),
    cursor_coordinates: bool,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
) -> String {
    let Some(rules) = source.rules else {
        return String::new();
    };
    let Some(terrain) = view.resolved_terrain() else {
        return String::new();
    };
    let observer_view = view.session().is_observer_view();
    let viewer = view.session().active_player_view_house();
    if !observer_view && viewer.is_none() {
        return String::new();
    }
    if cursor_coordinates {
        let point = crate::map::terrain::screen_to_plane_leptons(world.0, world.1);
        return format!("({},{})", point.x / 256, point.y / 256);
    }
    if let Some(viewer) = viewer
        && let Some(text) =
            tactical_cell_tip_text(view.fog(), terrain, viewer, world, false, |key| {
                csf.map(|csf| csf.text(key).into_owned())
                    .unwrap_or_default()
            })
    {
        return text;
    }
    // Score the same spans and painted anchors as the cursor. The common
    // pick keeps display order for ties and checks the clicked cell last.
    let sim = view.simulation();
    let spans = frame.map(|frame| frame.display_members(sim).pick_spans());
    let picked = crate::app::input::entity_pick::pick_object_with_spans(
        source,
        spans,
        world.0,
        world.1,
        viewer,
        observer_view,
    )
    .and_then(|object| match object {
        crate::sim::occupancy::CellObjectMember::Entity(id) => view.entities().get(id),
        crate::sim::occupancy::CellObjectMember::Terrain(_) => None,
    });
    // RESIDUAL (dormant: retail Tiberiums set no UIName): a non-Techno pick,
    // a tree, sends Display::GetTooltipText 0x004AE4F0 to CellClass::GetUIName
    // 0x00484FF0 (call 0x004AE68A), the clicked cell's Tiberium UIName.
    // AbstractTypeClass::ReadINI 0x00410A60 leaves it the empty string without
    // a UIName key, so no tip shows either way. A mod's Tiberium UIName would
    // show over a tree on ore; VERA shows none and does not read that key.
    let Some(entity) = picked else {
        return String::new();
    };
    let Some(object) = rules.object(view.interner().resolve(entity.type_ref())) else {
        return String::new();
    };
    if (observer_view || !entity.seldom.discovery.owned_by_current_house()) && object.invisible {
        return String::new();
    }
    let ares = rules.ares();
    let nominal_survivor = view.entities().nominal_survivor(entity.stable_id());
    match entity.category() {
        EntityCategory::Infantry if nominal_survivor => {
            return csf.map_or_else(
                || "TXT_TECHNICIAN".to_owned(),
                |csf| csf.text("TXT_TECHNICIAN").into_owned(),
            );
        }
        EntityCategory::Infantry
            if let Some(viewer) = viewer
                && entity.active_disguise().is_some()
                && !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(sim.house_alliances()),
                    view.interner(),
                    entity.owner(),
                    viewer,
                ) =>
        {
            return sim
                .forced_disguise_type(entity.stable_id(), rules)
                .and_then(|kind| rules.object(view.interner().resolve(kind)))
                .map_or_else(String::new, |disguise| {
                    crate::assets::csf_file::type_ui_name(disguise.ui_name.as_deref(), csf)
                });
        }
        EntityCategory::Structure
            if ares
                && let Some(viewer) = viewer
                && let Some(label) = ares_enemy_ui_name(sim, entity, object, viewer) =>
        {
            return crate::assets::csf_file::type_ui_name(Some(label), csf);
        }
        EntityCategory::Structure | EntityCategory::Infantry => {}
        EntityCategory::Aircraft => {}
        EntityCategory::Unit => {
            if let Some(viewer) = viewer
                && entity.is_disguised_to(
                    viewer,
                    Some(view.fog()),
                    Some(sim.house_alliances()),
                    view.interner(),
                )
                && let Some(kind) = sim.forced_disguise_type(entity.stable_id(), rules)
            {
                if entity.disguise_house(true, Some(viewer), false).is_none() {
                    return String::new();
                }
                return rules.object(view.interner().resolve(kind)).map_or_else(
                    String::new,
                    |disguise| {
                        crate::assets::csf_file::type_ui_name(disguise.ui_name.as_deref(), csf)
                    },
                );
            }
            if object.turret_count > 0 && object.has_turret_tooltips {
                return unit_turret_tip_text(&view, rules, entity, object, csf);
            }
        }
    }
    crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf)
}

/// Ares BuildingClass_GetUIName (10015DA0, hook 0x459ED0): the type's
/// `EnemyUIName` for a `viewer` the building's owner does not count as an
/// ally, unless its DisplayProductionTo holds the viewer; `None` keeps the
/// type's own name.
fn ares_enemy_ui_name<'r>(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    object: &'r crate::rules::object_type::ObjectType,
    viewer: crate::sim::intern::InternedId,
) -> Option<&'r str> {
    object.enemy_ui_name().filter(|_| {
        !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            entity.owner(),
            viewer,
        ) && !entity.shows_production_to(viewer)
    })
}

/// `UnitClass::GetUIName @ 0x00746B20`'s turret formatter
/// (`0x00746B88..0x00746C6E`): swprintf("%s %s") of a turret word and the
/// actual Type+60. With an infantry first passenger the word follows the
/// current turret (`+0x124`): 0 Rocket, 1 Machine Gun, 2 Repair, 3 the
/// passenger's own UIName; a `UseOwnName=` passenger (`+0xECA`) names itself
/// on every turret but 0 and 2. Any other case says Rocket (`0x00746C3F`).
fn unit_turret_tip_text(
    view: &crate::sim::runtime::SimView<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> String {
    // When Ares plays in the game (`RuleSet::ares`), Ares
    // UnitGetUIName746B89 ->1004BF20 returns the configured full weapon-mode
    // name before the original passenger/turret formatter.
    let ares = rules.ares();
    if ares
        && let Some(label) = object
            .gunner_turrets
            .weapon_ui_name(entity.current_weapon_number())
    {
        return crate::assets::csf_file::type_ui_name(Some(label), csf);
    }
    let tip = |key: &str| csf.map_or_else(|| key.to_owned(), |csf| csf.text(key).into_owned());
    let passenger = entity
        .passenger_role()
        .cargo()
        .and_then(|cargo| cargo.passengers().first())
        .and_then(|&id| view.entities().get(id))
        .filter(|passenger| passenger.category().is_infantry())
        .and_then(|passenger| rules.object(view.interner().resolve(passenger.type_ref())));
    let word = match passenger {
        Some(passenger) => match (entity.current_turret_index(), passenger.use_own_name) {
            (0, _) => tip("Tip:Rocket"),
            (1, false) => tip("Tip:MachineGun"),
            (2, _) => tip("Tip:Repair"),
            (3, _) | (_, true) => {
                crate::assets::csf_file::type_ui_name(passenger.ui_name.as_deref(), csf)
            }
            _ => tip("Tip:Rocket"),
        },
        None => tip("Tip:Rocket"),
    };
    let own = crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf);
    if ares {
        // Ares spacing hook746C55 ->1004BF90 separates nonempty pieces only.
        if word.is_empty() {
            return own;
        }
        if own.is_empty() {
            return word;
        }
    }
    format!("{word} {own}")
}

fn tactical_tip_text(
    config: &crate::app::config::Config,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
) -> String {
    let input = match_state.input;
    let Some(view) = match_state.sim_view() else {
        return String::new();
    };
    // Actual Mouse vtable7E1964+68 ->693060 runs before CursorCheat too.
    if input.tactical_mouse().is_captured()
        || view.session().input_locked()
        || input.pending_camera_scroll().blocks_tactical_tooltip()
        || crate::app::input::camera::cursor_outside_map(input, match_state.sim_runtime)
    {
        return String::new();
    }
    // CursorCheat returns coordinates before reaching the entity picker.
    if input.cursor_coordinates_enabled() {
        return tactical_tip_at_cursor(config, match_state, rules, strings, view);
    }
    match_state.match_presentation.tactical_tip_cache().resolve(
        match_state.sim_runtime,
        input.cursor_px(),
        || tactical_tip_at_cursor(config, match_state, rules, strings, view),
    )
}

/// The last tactical tip answered with the world home (`sim_host::home_answer`),
/// kept in a closed presentation owner because the tooltip draw asks through `&`.
#[derive(Debug, Default)]
pub(crate) struct TacticalTipCache {
    seen: std::cell::RefCell<((i32, i32), String)>,
}

impl TacticalTipCache {
    /// Display::GetTooltipText (0x004AE4F0) picks live entities. The answer
    /// published before lending the world applies only to the cursor it used.
    pub(crate) fn resolve(
        &self,
        host: &crate::app::match_runtime::sim_host::SimHost,
        cursor: (i32, i32),
        resolve: impl FnOnce() -> String,
    ) -> String {
        let (at, text) = crate::app::match_runtime::sim_host::home_answer(host, &self.seen, || {
            (cursor, resolve())
        });
        if at == cursor { text } else { String::new() }
    }

    pub(crate) fn store(&self, cursor: (i32, i32), text: String) {
        *self.seen.borrow_mut() = (cursor, text);
    }

    pub(crate) fn clear(&self) {
        self.seen.borrow_mut().1.clear();
    }
}

fn tactical_tip_at_cursor(
    config: &crate::app::config::Config,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    view: crate::sim::runtime::SimView<'_>,
) -> String {
    let input = match_state.input;
    let world = crate::app::input::camera::screen_point_to_world(
        match_state.input,
        input.cursor_x(),
        input.cursor_y(),
    );
    let source = match_state.presented_world(config, rules, view.simulation());
    let frame = match_state
        .match_presentation
        .frame(match_state.sim_runtime);
    tactical_world_tip_text_for_viewer(
        view,
        source,
        strings.table(),
        world,
        input.cursor_coordinates_enabled(),
        frame.as_deref(),
    )
}

pub fn answer_kept_tactical_tip(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: PresentationFrontend<'_>,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) {
    let input = match_state.input;
    let tips = match_state.match_presentation.tooltips();
    if *frontend.screen == GameScreen::InGame
        && !match_state.paused()
        && !frontend.keyboard_dialog_open
        && input.cursor_visibility().is_visible()
        && !input.cursor_coordinates_enabled()
        && tips.may_read_text(
            ID_TACTICAL_TIP,
            tactical_tip_rect(
                platform,
                renderer,
                frontend.screen,
                match_state.match_presentation,
                settings,
            ),
        )
    {
        // Prepare during the show delay as well. It can expire while the
        // tick owns the world, before the next opportunity to pick.
        let text = tactical_tip_text(config, match_state, rules, strings);
        match_state
            .match_presentation
            .tactical_tip_cache()
            .store(input.cursor_px(), text);
    } else {
        match_state.match_presentation.tactical_tip_cache().clear();
    }
}

fn tactical_tip_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> TipRect {
    let (x, y, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        settings,
    );
    TipRect::new(x as i32, y as i32, width as i32, height as i32)
}

/// Callback479050 reads WWMouse+0C through virtual+28 (7B89F0), returning
/// NULL at47905F for negative display depth before Mouse6D1800 resolves text.
/// Show724AD0 clears an active NULL tip without changing its timer; the
/// service's empty-text path preserves that behavior. Direct descriptor
/// labels (repair6AC130/sell6AC0DD) bypass this callback in Show724AD0.
/// Source: `python -m tools.native_inspect disasm 0x479050 --bytes 0x26`.
fn dynamic_tip_text(
    cursor: crate::app::input::cursor::CursorVisibility,
    resolve: impl FnOnce() -> String,
) -> String {
    if cursor.is_visible() {
        resolve()
    } else {
        String::new()
    }
}

/// gamemd re-formats a tab/scroll tip as `"<tip>\n(<Tip:Disabled>)"` when the
/// gadget's enable test fails. Cameo tips return before this step, and the
/// repair/sell ids never reach it. `disabled == false` returns the tip
/// unchanged, so this is the native branch, not an added gate.
fn with_disabled_suffix(strings: &Strings, tip: String, disabled: bool) -> String {
    if !disabled || tip.is_empty() {
        return tip;
    }
    let suffix = strings.text(TIP_LABEL_DISABLED);
    format_csf(
        TIP_DISABLED_FORMAT,
        &[CsfArg::Str(&tip), CsfArg::Str(&suffix)],
    )
}

/// `SidebarClass::GetTooltipText @ 0x006AC210` for the gadgets with a `Tip:*`
/// label: 200 reads R-UP, 0xC9 R-DN and 0xCB..0xCE the four tabs. Each label
/// gets the `Tip:Disabled` suffix when that gadget's `IsEnabled` fails
/// (`0x006AC24E`), the scroll pair included.
fn sidebar_button_tip(view: &SidebarView, id: u16) -> Option<(&'static str, bool)> {
    match id {
        ID_SCROLL_UP => Some((TIP_LABEL_SCROLL_UP, view.scroll_up_button.disabled)),
        ID_SCROLL_DOWN => Some((TIP_LABEL_SCROLL_DOWN, view.scroll_down_button.disabled)),
        _ => {
            let index = usize::from(id.checked_sub(ID_TAB_BASE)?);
            Some((*TIP_LABELS_TAB.get(index)?, view.tabs.get(index)?.disabled))
        }
    }
}

fn sidebar_button_tip_text(
    strings: &Strings,
    cursor: CursorVisibility,
    view: &SidebarView,
    id: u16,
) -> String {
    dynamic_tip_text(cursor, || {
        sidebar_button_tip(view, id)
            .map(|(label, disabled)| with_disabled_suffix(strings, strings.text(label), disabled))
            .unwrap_or_default()
    })
}

/// Cameo tooltip text for a buildable slot.
///
/// gamemd formats the localized `UIName` and the item cost through CSF
/// `TXT_MONEY_FORMAT_2`, then walks the formatted buffer and rewrites **every**
/// space as a line feed. That includes the space the format string itself puts
/// between the name and the price, so a Grizzly Battle Tank cameo tip is four
/// stacked lines — `Grizzly` / `Battle` / `Tank` / `$700` — not one line and
/// not a name/price pair.
///
/// StripClass::GetCameoTooltip 6A92E0, which returns a super weapon's bare
/// name. Its `TXT_MONEY_FORMAT_1` branch and DrawCameoText 6AC480 need
/// ShowCameoNames (+0x53A4), which only the constructor 6A4E60 writes (0).
/// Its `EntryCount < 75` guard has no counterpart here; no strip reaches 75
/// entries with retail rules.
fn cameo_tip_text(money_format: Option<&str>, name: &str, cost: Option<i64>) -> String {
    let formatted = match (money_format, cost) {
        (Some(fmt), Some(cost)) => format_csf(fmt, &[CsfArg::Str(name), CsfArg::Int(cost)]),
        // VERA-internal: gamemd has neither case — a failed CSF load is fatal
        // there and every buildable cameo carries a cost — so this only keeps
        // an assetless dev run readable. gamemd equivalent UNCHECKED.
        _ => name.to_string(),
    };
    formatted.replace(' ', "\n")
}

/// A client module's `ItemTooltips` text for the type of the cameo at
/// `slot`, on a line after its tip (RFC 0001 appendix 7.10): the line the
/// module wrote on the grid the cameo is in, the sidebar's own included. A
/// super weapon is named by its section, any other cameo by its type.
fn with_item_tooltip(
    match_state: PresentationMatch<'_>,
    view: &SidebarView,
    slot: usize,
    item: &crate::ui::sidebar::SidebarItem,
    tip: String,
) -> String {
    let Some(ui) = match_state.ui_modules else {
        return tip;
    };
    let type_name = item
        .super_weapon_section
        .as_deref()
        .unwrap_or(&item.type_id);
    let extra = crate::app::input::chrome_input::cameo_grid_node(
        match_state.match_presentation,
        view,
        slot,
    )
    .and_then(|grid| ui.item_tooltip(grid, type_name));
    match extra {
        Some(extra) if tip.is_empty() => extra,
        Some(extra) => format!("{tip}\n{extra}"),
        None => tip,
    }
}

fn left_sw_bar_tip_label(display_name: &str, silo_index: Option<usize>) -> String {
    match silo_index {
        Some(n) => format!("{display_name} #{n}"),
        None => display_name.to_owned(),
    }
}

fn superweapon_money_tip(money_format: Option<&str>, name: &str, amount: i32) -> String {
    if amount < 0 {
        cameo_tip_text(money_format, name, Some(-i64::from(amount)))
    } else {
        // Keep stock zero-cost Super tooltips verbatim, including spaces.
        name.to_owned()
    }
}

/// `RadarClass` slot +0x88 @ 0x00654320 registers the two radar-top buttons
/// with a CSF label: 0xF2 `Tip:BriefingButton` while GameMode is 0, else
/// `Tip:DiplomacyButton`, and 0xF3 `Tip:OptionsButton`. A labelled tip is
/// loaded straight from the string table (ToolTipManager::Process 0x00724AE0),
/// so neither gets the sidebar's `Tip:Disabled` suffix. The radar's own
/// `GetTooltipText @ 0x00658770` only forwards to DisplayClass's.
fn radar_button_tip_labels(game_mode_nonzero: bool) -> [(u16, &'static str); 2] {
    let diplomacy = if game_mode_nonzero {
        "Tip:DiplomacyButton"
    } else {
        "Tip:BriefingButton"
    };
    [(ID_DIPLOMACY, diplomacy), (ID_OPTIONS, "Tip:OptionsButton")]
}

fn sync_in_game_regions(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: PresentationFrontend<'_>,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    demand: TextDemand,
) {
    let tactical_rect = tactical_tip_rect(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        settings,
    );
    let regions = in_game_regions(
        platform,
        config,
        renderer,
        frontend,
        match_state.as_view(),
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        strings,
        settings,
        demand,
    );
    let tips = match_state.match_presentation.tooltips_mut();
    tips.set_tactical_rect(Some(tactical_rect));
    tips.sync_regions(&regions);
}

/// Sidebar regions, mirroring the native registration set: tabs and scroll
/// arrows from their `Tip:*` labels (with the disabled suffix), repair/sell
/// from direct CSF keys, cameos through the money format. All HUD chrome
/// regions register ahead of `ID_TACTICAL_TIP` so no overlay or sidebar chrome
/// can be occluded by the battlefield fallback. Only the text `demand` reads is
/// resolved.
fn in_game_regions(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    frontend: PresentationFrontend<'_>,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    demand: TextDemand,
) -> Vec<TipRegion> {
    let Some(view) = current_sidebar_view(match_state.match_presentation) else {
        return Vec::new();
    };
    let tips = match_state.match_presentation.tooltips();
    let region = |id: u32, rect: TipRect, text: &dyn Fn() -> String| {
        TipRegion::new(
            id,
            rect,
            if demand.reads(tips, id, rect) {
                text()
            } else {
                String::new()
            },
        )
    };
    let cameo_region = |id: u32, rect: TipRect, text: &dyn Fn() -> String| {
        TipRegion::corner_anchored(
            id,
            rect,
            if demand.reads(tips, id, rect) {
                text()
            } else {
                String::new()
            },
        )
    };
    let frame = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        frontend.screen,
        match_state.match_presentation.sidebar_layout_spec(),
    );
    let cursor = *match_state.input.cursor_visibility();
    let mut regions: Vec<TipRegion> = Vec::with_capacity(9 + view.items.len());
    // Experimental Left Support Powers & Superweapons bar lies over the left
    // edge of the tactical viewport, so register its slot tips (and silent
    // panel blocker) BEFORE `ID_TACTICAL_TIP` (`TooltipService` hits the first
    // matching region).
    {
        let left_bar = match_state.match_presentation.sidebar().left_sw_bar();
        if left_bar.is_visible() && left_bar.is_expanded() {
            for (index, entry) in left_bar.entries().iter().enumerate() {
                let rect = TipRect::new(
                    entry.rect.x.round() as i32,
                    entry.rect.y.round() as i32,
                    entry.rect.w.round() as i32,
                    entry.rect.h.round() as i32,
                );
                let text = || {
                    dynamic_tip_text(cursor, || {
                        let amount = rules
                            .and_then(|rules| {
                                let super_type = rules.super_weapon(&entry.type_id)?;
                                Some(crate::sim::superweapon::financial_type(rules, super_type))
                            })
                            .map_or(0, |super_type| super_type.money_amount);
                        let money_format =
                            strings.table().map(|csf| csf.text(CAMEO_TIP_MONEY_FORMAT));
                        let silo = left_bar
                            .show_silo_numbers()
                            .then_some(entry.silo_index)
                            .flatten();
                        let label = left_sw_bar_tip_label(&entry.display_name, silo);
                        superweapon_money_tip(money_format.as_deref(), &label, amount)
                    })
                };
                regions.push(region(LEFT_SW_BAR_TIP_ID_BASE + index as u32, rect, &text));
            }
            if let Some(panel) = left_bar.panel_rect() {
                regions.push(TipRegion::new(
                    LEFT_SW_BAR_PANEL_TIP_ID,
                    TipRect::new(
                        panel.x.round() as i32,
                        panel.y.round() as i32,
                        panel.w.round() as i32,
                        panel.h.round() as i32,
                    ),
                    String::new(),
                ));
            }
        }
        if let Some(toggle) = left_bar.toggle_rect() {
            regions.push(TipRegion::new(
                LEFT_SW_BAR_TOGGLE_TIP_ID,
                TipRect::new(
                    toggle.x.round() as i32,
                    toggle.y.round() as i32,
                    toggle.w.round() as i32,
                    toggle.h.round() as i32,
                ),
                String::new(),
            ));
        }
    }
    // Phobos left superweapon sidebar overlaps the tactical viewport, so
    // register its slots lazily before `ID_TACTICAL_TIP`.
    {
        let presentation = &match_state.match_presentation;
        let sw = presentation.sidebar().sw_sidebar();
        if sw.ui.enabled && presentation.sidebar().projection().model.sw_sidebar_expanded() {
            for (index, entry) in sw.entries.iter().enumerate() {
                let rect = TipRect::new(
                    entry.rect.x.round() as i32,
                    entry.rect.y.round() as i32,
                    entry.rect.w.round() as i32,
                    entry.rect.h.round() as i32,
                );
                let text = || {
                    dynamic_tip_text(cursor, || {
                        let amount = rules
                            .and_then(|rules| {
                                let super_type = rules.super_weapon(&entry.type_id)?;
                                Some(crate::sim::superweapon::financial_type(rules, super_type))
                            })
                            .map_or(0, |super_type| super_type.money_amount);
                        let money_format =
                            strings.table().map(|csf| csf.text(CAMEO_TIP_MONEY_FORMAT));
                        superweapon_money_tip(
                            money_format.as_deref(),
                            &entry.view.display_name,
                            amount,
                        )
                    })
                };
                regions.push(region(SW_SIDEBAR_TIP_ID_BASE + index as u32, rect, &text));
            }
        }
    }
    // Power meter before sidebar gadgets: registration order decides the hit.
    // Each unlocked frame pass republishes these retained House values.
    let power_rect = crate::ui::sidebar::power_bar_rect(
        &view.layout,
        *match_state.match_presentation.sidebar_layout_spec(),
    );
    regions.push(region(ID_POWER_TIP, tip_rect(frame, power_rect), &|| {
        dynamic_tip_text(cursor, || {
            strings
                .table()
                .map(|csf| {
                    format_csf(
                        csf.text(TIP_LABEL_POWER_DRAIN).as_ref(),
                        &[
                            CsfArg::Int(i64::from(view.power_produced)),
                            CsfArg::Int(i64::from(view.power_drained)),
                        ],
                    )
                })
                .unwrap_or_default()
        })
    }));
    for (i, tab) in view.tabs.iter().enumerate() {
        let id = ID_TAB_BASE + i as u16;
        regions.push(region(u32::from(id), tip_rect(frame, tab.rect), &|| {
            sidebar_button_tip_text(strings, cursor, view, id)
        }));
    }
    regions.push(region(
        crate::app::input::chrome_input::ID_REPAIR as u32,
        tip_rect(frame, view.repair_button.rect),
        &|| dynamic_tip_text(cursor, || strings.text("TXT_REPAIR_MODE")),
    ));
    regions.push(region(
        crate::app::input::chrome_input::ID_SELL as u32,
        tip_rect(frame, view.sell_button.rect),
        &|| dynamic_tip_text(cursor, || strings.text("TXT_SELL_MODE")),
    ));
    for (id, button) in [
        (ID_SCROLL_DOWN, &view.scroll_down_button),
        (ID_SCROLL_UP, &view.scroll_up_button),
    ] {
        regions.push(region(u32::from(id), tip_rect(frame, button.rect), &|| {
            sidebar_button_tip_text(strings, cursor, view, id)
        }));
    }
    let game_mode_nonzero = match_state.session_mode().is_nonzero();
    for ((id, label), button) in radar_button_tip_labels(game_mode_nonzero)
        .into_iter()
        .zip(&view.top_buttons)
    {
        regions.push(region(u32::from(id), tip_rect(frame, button.rect), &|| {
            dynamic_tip_text(cursor, || strings.text(label))
        }));
    }
    for (slot, item) in view.items.iter().enumerate() {
        let text = || {
            dynamic_tip_text(cursor, || {
                let tip = if item.is_superweapon {
                    // The retained view carries the same native UIName used for
                    // ordering. Only explicitly paid Supers add a localized cost.
                    let amount = item
                        .super_weapon_section
                        .as_deref()
                        .and_then(|name| {
                            let rules = rules?;
                            Some(crate::sim::superweapon::financial_type(
                                rules,
                                rules.super_weapon(name)?,
                            ))
                        })
                        .map_or(0, |sw| sw.money_amount);
                    let money_format = strings.table().map(|csf| csf.text(CAMEO_TIP_MONEY_FORMAT));
                    superweapon_money_tip(money_format.as_deref(), &item.display_name, amount)
                } else {
                    let money_format = strings.table().map(|csf| csf.text(CAMEO_TIP_MONEY_FORMAT));
                    cameo_tip_text(
                        money_format.as_deref(),
                        &item.display_name,
                        item.cost.map(i64::from),
                    )
                };
                with_item_tooltip(match_state, view, slot, item, tip)
            })
        };
        regions.push(cameo_region(
            CAMEO_TIP_ID_BASE + slot as u32,
            tip_rect(frame, item.rect),
            &text,
        ));
    }
    // Register the bottom command bar ahead of the tactical battlefield
    // fallback so its buttons always win over objects behind the bar.
    for (id, rect, label) in crate::app::input::chrome_input::command_bar_tooltips(
        &crate::app::input::chrome_input::command_bar_places(
            platform,
            renderer,
            frontend.screen,
            match_state,
            rules,
            settings,
        ),
    ) {
        regions.push(region(
            u32::from(id),
            TipRect::new(rect.x, rect.y, rect.w, rect.h),
            &|| dynamic_tip_text(cursor, || strings.text(label)),
        ));
    }
    // Tactical viewport registers last as the battlefield fallback.
    regions.push(region(
        ID_TACTICAL_TIP,
        tactical_tip_rect(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            settings,
        ),
        &|| {
            dynamic_tip_text(cursor, || {
                tactical_tip_text(config, match_state, rules, strings)
            })
        },
    ));
    regions
}

/// In-game tooltip draw: `(fill, outline, text)` instances, drawn between the
/// chat overlay and the software cursor (study O10).
pub(crate) fn build_tooltip_instances(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    hud: &mut TextHud,
) -> (
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
    Option<[u32; 2]>,
) {
    let Some(tip) = match_state.match_presentation.tooltips().active() else {
        return (Vec::new(), Vec::new(), Vec::new(), None);
    };
    let place = crate::app::presentation::field_parts::layout(match_state.match_presentation);
    if *screen != GameScreen::InGame
        || !place.shows_tooltip
        || !match_state.input.cursor_visibility().is_visible()
    {
        return (Vec::new(), Vec::new(), Vec::new(), None);
    }
    // gamemd draws the tip in the current sidebar text colour, so the same
    // side-dependent colour the cameo labels use — not a fixed yellow. Ares
    // `[Side] ToolTipColor=` (`SideExt+80`, applied by
    // `Game_InitializeToolTipColor @ 0x1002F360`) replaces it.
    let tint = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            runtime
                .resources
                .rules
                .side_tooltip_color(current_sidebar_side(match_state.sim_runtime, rules))
        })
        .map(|rgb| rgb.map(|channel| f32::from(channel) / 255.0))
        .unwrap_or_else(|| {
            crate::render::sidebar_text::side_text_tint(
                match_state
                    .match_presentation
                    .sidebar_layout_spec()
                    .side_text,
            )
        });
    let sw = renderer.render_width(screen) as f32;
    let sh = renderer.render_height(screen) as f32;
    let tips = match_state.match_presentation.tooltips();
    let region = tooltip_surface_region(
        [tip.x, tip.y],
        sw,
        sh,
        tips.tactical_rect(),
        place.tooltip.hold.is_some(),
    );
    let mut sticky = tips.sticky_size();
    let (fill, border, text) = draw_tooltip_with_metrics(
        &renderer.bit_font,
        &tip.text,
        [tip.x, tip.y],
        region,
        tint,
        // All three tooltip lanes are drawn by `draw_pooled_ui`, which binds
        // the UI camera. That uniform still carries the rounded *world* camera
        // position and the shader subtracts it, so every screen-space UI lane
        // has to add it back — the sidebar text lane and the software cursor
        // both do. `tip.x/y` are cursor coordinates, already screen space, so
        // without this the popup is displaced by the whole camera offset and
        // leaves the screen as soon as the player scrolls.
        [match_state.input.camera_x(), match_state.input.camera_y()],
        // The darken strip is only the "a real FNT loaded" sentinel here (the
        // 5x7 fallback builds none); the pop-up itself no longer draws with it.
        renderer.bit_font.darken_texture().is_some(),
        place.tooltip,
        tip.anchor_rect,
        |w, h| {
            sticky = [sticky[0].max(w), sticky[1].max(h)];
            sticky
        },
        hud,
    );
    (fill, border, text, Some(sticky))
}

/// Choose the wrapping and clamping pane for a tooltip: tactical viewport when
/// the cursor lies on the battlefield, sidebar strip when it lies on the
/// sidebar, or the full surface for corner-anchored custom layouts.
fn tooltip_surface_region(
    tip_xy: [i32; 2],
    screen_w: f32,
    screen_h: f32,
    tactical_rect: Option<TipRect>,
    corner_fixed_layout: bool,
) -> [f32; 4] {
    if corner_fixed_layout {
        return [0.0, 0.0, screen_w, screen_h];
    }
    let Some(tactical) = tactical_rect else {
        return [0.0, 0.0, screen_w, screen_h];
    };
    if tactical.w <= 0 || tactical.w as f32 >= screen_w {
        return [0.0, 0.0, screen_w, screen_h];
    }
    let tx = tactical.x as f32;
    let tw = tactical.w as f32;
    if tactical.x == 0 {
        if tip_xy[0] <= tactical.x + tactical.w {
            [0.0, 0.0, tw, screen_h]
        } else {
            [tw, 0.0, (screen_w - tw).max(1.0), screen_h]
        }
    } else if tip_xy[0] <= tactical.x {
        [0.0, 0.0, tx.max(1.0), screen_h]
    } else {
        [tx, 0.0, (screen_w - tx).max(1.0), screen_h]
    }
}

/// Geometry half of [`build_tooltip_instances`], split out so the box metrics
/// and the UI-camera compensation are reachable from a unit test.
#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
pub(crate) fn draw_tooltip(
    font: &crate::render::bit_font::BitFont,
    text: &str,
    tip_xy: [i32; 2],
    region: [f32; 4],
    tint: [f32; 3],
    camera_offset: [f32; 2],
    with_fill: bool,
    place: crate::ui::field_layout::TooltipPlace,
    hud: &mut TextHud,
) -> (
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
) {
    draw_tooltip_with_metrics(
        font,
        text,
        tip_xy,
        region,
        tint,
        camera_offset,
        with_fill,
        place,
        None,
        |w, h| [w, h],
        hud,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_tooltip_with_metrics(
    font: &crate::render::bit_font::BitFont,
    text: &str,
    tip_xy: [i32; 2],
    region: [f32; 4],
    tint: [f32; 3],
    camera_offset: [f32; 2],
    with_fill: bool,
    place: crate::ui::field_layout::TooltipPlace,
    anchor_rect: Option<TipRect>,
    mut record_sticky_size: impl FnMut(u32, u32) -> [u32; 2],
    hud: &mut TextHud,
) -> (
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
    Vec<SpriteInstance>,
) {
    let region_w = region[2].max(0.0) as u32;
    let (mut layout, [measured_w, measured_h]) = size_tip_box(font, text, region_w);
    let [sticky_w, sticky_h] =
        record_sticky_size(measured_w.ceil() as u32, measured_h.ceil() as u32);
    let mut placement_w = sticky_w as f32;
    let mut placement_h = sticky_h as f32;
    if region_w > 0 && placement_w >= region[2] {
        layout = font.wrap_layout(text, region_w.saturating_sub(TIP_BOX_PAD[0] as u32));
        let [rewrap_w, rewrap_h] = record_sticky_size(
            (layout.width as f32 + TIP_BOX_PAD[0]).ceil() as u32,
            (layout.height as f32 + TIP_BOX_PAD[1]).ceil() as u32,
        );
        placement_w = rewrap_w as f32;
        placement_h = rewrap_h as f32;
    }
    let current_w = layout.width as f32 + TIP_BOX_PAD[0];
    let current_h = layout.height as f32 + TIP_BOX_PAD[1];
    let box_w = layout.width as f32 + TIP_DRAW_PAD[0];
    let box_h = layout.height as f32 + TIP_DRAW_PAD[1];
    let [bx, by] = if let Some([x, y]) = place.fixed_in(region, [box_w, box_h]) {
        [
            x.clamp(region[0], region[0] + (region[2] - box_w).max(0.0)),
            y.clamp(region[1], region[1] + (region[3] - box_h).max(0.0)),
        ]
    } else if let Some(owner) = anchor_rect {
        let mid_x = region[0] + region[2] * 0.5;
        let mid_y = region[1] + region[3] * 0.5;
        let ax = if (owner.x as f32) < mid_x {
            (owner.x + owner.w - 5) as f32
        } else {
            owner.x as f32 - current_w + 5.0
        }
        .max(region[0])
        .min(region[0] + (region[2] - box_w).max(0.0));
        let ay = if (owner.y as f32) < mid_y {
            (owner.y + owner.h - 5) as f32
        } else {
            owner.y as f32 - current_h + 5.0
        }
        .max(region[1])
        .min(region[1] + (region[3] - box_h).max(0.0));
        [ax, ay]
    } else {
        let bx = place_tip_x(
            tip_xy[0] as f32,
            place.x as f32,
            placement_w,
            region[0],
            region[2],
        )
        .min(region[0] + (region[2] - box_w).max(0.0))
        .max(region[0]);
        let by = place_tip_y(
            tip_xy[1] as f32,
            place.y as f32,
            placement_h,
            region[1],
            region[3],
        );
        [bx, by]
    };

    // The box, its outline and its lines as nodes of `hud`: the box solid
    // black (not the sidebar darken strip: the retail tip fill hides
    // whatever it lands on instead of dimming it, so the pop-up stays
    // legible over bright cameo art and the tactical map) behind the
    // outline (0.00021, 0.000205) behind the text (0.00020), in the side's
    // exact colour.
    hud.begin();
    let color = text_hud::rounded(tint);
    let whole = |x: f32, y: f32, w: f32, h: f32| {
        vera20k_gui::Rect::new(x as i32, y as i32, w.ceil() as i32, h.ceil() as i32)
    };
    if with_fill {
        hud.fill(
            whole(bx, by, box_w, box_h),
            [bx + camera_offset[0], by + camera_offset[1]],
            [box_w, box_h],
            text_hud::rgb([0; 3]),
            0.00021,
        );
    }
    for (x, y, w, h) in [
        (bx, by, box_w, TIP_BORDER_PX),
        (bx, by + box_h - TIP_BORDER_PX, box_w, TIP_BORDER_PX),
        (bx, by, TIP_BORDER_PX, box_h),
        (bx + box_w - TIP_BORDER_PX, by, TIP_BORDER_PX, box_h),
    ] {
        hud.fill_tinted(
            whole(x, y, w, h),
            [x + camera_offset[0], y + camera_offset[1]],
            [w, h],
            color,
            0.000205,
            Some(tint),
        );
    }
    let line_advance = font.cell_height();
    for (i, span) in layout.lines.iter().enumerate() {
        let line = &text[span.start_byte..span.end_byte];
        let x = bx + TIP_TEXT_INSET[0];
        let y = by + TIP_TEXT_INSET[1] + i as f32 * line_advance;
        hud.text_tinted(
            whole(x, y, box_w, line_advance),
            line,
            [x + camera_offset[0], y + camera_offset[1]],
            color,
            0.00020,
            None,
            Some(tint),
        );
    }
    hud.finish(font);
    let mut boxes = hud.boxes().copied();
    let fill = if with_fill {
        boxes.next().into_iter().collect()
    } else {
        Vec::new()
    };
    (fill, boxes.collect(), hud.glyphs().copied().collect())
}

/// Slide the tooltip horizontally inside the pane when it would pass the right
/// edge, keeping its left edge inside the pane rather than jumping past the
/// cursor.
fn place_tip_x(cursor: f32, offset: f32, size: f32, start: f32, extent: f32) -> f32 {
    let forward = cursor + offset;
    let max_x = start + (extent - size).max(0.0);
    forward.min(max_x).max(start)
}

/// Place the tooltip below the cursor, flipping directly above the cursor
/// (`cursor - size`) when it would extend past the bottom of the pane.
fn place_tip_y(cursor: f32, offset: f32, size: f32, start: f32, extent: f32) -> f32 {
    let forward = cursor + offset;
    let pos = if forward + size > start + extent {
        cursor - size
    } else {
        forward
    };
    pos.max(start)
}

/// Native popup sizing: measure the tip with the region width as the wrap
/// limit, add `+4` width and `+3` height, and if that box is not narrower than
/// the region, measure again at `region_width - 4` and re-pad. Returns the
/// layout the draw pass must use together with the box size.
pub(crate) fn size_tip_box(
    font: &crate::render::bit_font::BitFont,
    text: &str,
    region_w: u32,
) -> (crate::render::bit_font::WrapLayout, [f32; 2]) {
    let mut layout = font.wrap_layout(text, region_w);
    let mut box_w = layout.width as f32 + TIP_BOX_PAD[0];
    if region_w > 0 && box_w >= region_w as f32 {
        layout = font.wrap_layout(text, region_w.saturating_sub(TIP_BOX_PAD[0] as u32));
        box_w = layout.width as f32 + TIP_BOX_PAD[0];
    }
    let box_h = layout.height as f32 + TIP_BOX_PAD[1];
    (layout, [box_w, box_h])
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::sim::vision_fixtures::FogStateFixtures;

    /// Retail English `TXT_MONEY_FORMAT_2`.
    const RETAIL_MONEY_FORMAT_2: &str = "%s $%d";

    /// Ares BuildingClass_GetUIName (10015DA0, hook 0x459ED0): the owner
    /// reads the type's name, a player it does not count as an ally the
    /// type's `EnemyUIName`.
    #[test]
    fn ares_enemy_ui_name_shows_to_a_non_allied_player() {
        use crate::rules::ruleset::RuleSet;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[BuildingTypes]\n0=POWR\n1=PLAIN\n[POWR]\nStrength=1\nEnemyUIName=NAME:Fake\n\
             [PLAIN]\nStrength=1\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let [powr, plain] = [("POWR", 6), ("PLAIN", 10)].map(|(name, x)| {
            sim.spawn_object(name, "Americans", x, 6, 0, &rules)
                .unwrap()
        });
        let viewer = |name| sim.interner().get(name).unwrap();
        let label = |id, name| {
            let entity = sim.entities().get(id).unwrap();
            let object = sim
                .interner()
                .object_type(entity.type_ref(), &rules)
                .unwrap();
            ares_enemy_ui_name(&sim, entity, object, viewer(name))
        };
        assert_eq!(label(powr, "Americans"), None);
        assert_eq!(label(powr, "Russians"), Some("NAME:Fake"));
        assert_eq!(label(plain, "Russians"), None);
    }

    #[test]
    fn radar_diplomacy_tip_reads_briefing_in_campaign() {
        assert_eq!(
            radar_button_tip_labels(false),
            [
                (ID_DIPLOMACY, "Tip:BriefingButton"),
                (ID_OPTIONS, "Tip:OptionsButton")
            ]
        );
        assert_eq!(radar_button_tip_labels(true)[0].1, "Tip:DiplomacyButton");
    }

    #[test]
    fn dynamic_provider_uses_cursor_depth_before_resolving_any_text() {
        use crate::app::input::cursor::CursorVisibility;

        for (level, expected_resolution) in [(-3, false), (-1, false), (0, false), (1, true)] {
            let mut cursor = CursorVisibility::default();
            cursor.restore_level(level);
            // A locked Scenario can retain positive cursor depth. The native
            // predicate is WWMouse's signed depth, not the Scenario flag.
            cursor.apply_input_lock(true, false);
            let mut resolved = false;
            let text = dynamic_tip_text(cursor, || {
                resolved = true;
                "dynamic text".to_owned()
            });
            assert_eq!(resolved, expected_resolution, "prior depth{level}");
            assert_eq!(text.is_empty(), !expected_resolution);
        }
    }

    #[test]
    fn mapped_nonlocal_objects_show_their_retail_names() {
        for (kind, owner) in [
            ("NAPOWR", "Russians"),
            ("E2", "Russians"),
            ("ORCA", "Russians"),
            ("CAHOSP", "Neutral"),
            ("CIV1", "Civilian"),
        ] {
            assert_mapped_tip_uses_retail_ui_name_and_clears_after_limbo(
                kind,
                owner,
                "British",
                "Display4AE66C virtual GetUIName",
            );
        }
    }

    #[test]
    fn infantry_tip_uses_raw_disguise_and_the_owners_directional_alliance() {
        let Some(mut fixture) = mapped_tip_fixture("SPY", "Russians", "British", None) else {
            return;
        };
        let sim = &mut fixture.runtime.simulation;
        let worn = sim.intern("E2");
        let viewer = sim.intern("British");
        sim.entity_mut_for_test(fixture.entity_id)
            .unwrap()
            .existing_disguise_for_test()
            .acquire(0, Some(worn), Some(viewer));
        // Infantry51F2C0 asks raw +C4, not observer-sensitive +C8: neither
        // disguise detectors nor a reverse-only alliance change its name.
        sim.fog_mut_for_test()
            .disguise_detect_add_at(viewer, (14, 14), 1);
        sim.house_alliances_mut_for_test()
            .insert("BRITISH".into(), ["RUSSIANS".into()].into());
        for (owner_allied, label) in [(false, "Name:E2"), (true, "Name:SPY")] {
            if owner_allied {
                fixture
                    .runtime
                    .simulation
                    .house_alliances_mut_for_test()
                    .insert("RUSSIANS".into(), ["BRITISH".into()].into());
            }
            assert_eq!(
                tactical_world_tip_text(
                    fixture.runtime.view(),
                    &fixture.runtime.resources.rules,
                    Some(&fixture.csf),
                    fixture.world,
                    false,
                ),
                fixture.csf.text(label),
            );
        }
    }

    #[test]
    fn unit_tip_distinguishes_a_missing_disguise_type_from_a_missing_house() {
        let Some(mut fixture) = mapped_tip_fixture("HTNK", "Russians", "British", None) else {
            return;
        };
        let sim = &mut fixture.runtime.simulation;
        let viewer = sim.intern("British");
        let worn = sim.intern("SREF");
        for (kind, house, label) in [
            (None, None, Some("Name:HTNK")),
            (Some(worn), None, None),
            (Some(worn), Some(viewer), Some("Name:SREF")),
        ] {
            fixture
                .runtime
                .simulation
                .entity_mut_for_test(fixture.entity_id)
                .unwrap()
                .disguise_mut_for_test()
                .acquire(0, kind, house);
            let before = fixture.runtime.simulation.state_hash();
            let text = tactical_world_tip_text(
                fixture.runtime.view(),
                &fixture.runtime.resources.rules,
                Some(&fixture.csf),
                fixture.world,
                false,
            );
            assert_eq!(
                text,
                label.map_or_else(String::new, |key| fixture.csf.text(key).into_owned())
            );
            assert_eq!(fixture.runtime.simulation.state_hash(), before);
        }
    }

    /// Retail FV (`TurretCount=4`, `HasTurretTooltips=yes`) through Unit746B20's
    /// turret formatter, each passenger boarded through the production Enter
    /// order: E1 and ENGINEER select turrets 1 and 2, GHOST (`UseOwnName=true`)
    /// turret 1 and SHK turret 3.
    #[test]
    fn retail_ifv_tip_names_its_turret_or_passenger() {
        for (passenger, expected) in [
            (None, "Rocket IFV"),
            (Some("E1"), "Machine Gun IFV"),
            (Some("ENGINEER"), "Repair IFV"),
            (Some("GHOST"), "SEAL IFV"),
            (Some("SHK"), "Tesla Trooper IFV"),
        ] {
            let Some(MappedTipFixture {
                mut runtime,
                csf,
                entity_id: ifv,
                world,
            }) = mapped_tip_fixture("FV", "British", "British", None)
            else {
                return;
            };
            if let Some(passenger) = passenger {
                let rules = &runtime.resources.rules;
                let sim = &mut runtime.simulation;
                let id = sim
                    .spawn_object(passenger, "British", 14, 13, 0, rules)
                    .unwrap();
                assert!(sim.apply_command(
                    "British",
                    &crate::sim::command::Command::clicked_mission(
                        id,
                        crate::sim::mission::MissionType::Enter,
                        crate::sim::combat::TargetKind::Entity(ifv),
                    ),
                    Some(rules),
                ));
                let grid = sim.path_grid_snapshot();
                for _ in 0..240 {
                    sim.advance_tick(&[], Some(rules), grid.as_deref(), None, 33);
                    if sim
                        .entities()
                        .get(id)
                        .is_some_and(|entity| entity.passenger_role().is_inside_transport())
                    {
                        break;
                    }
                }
                assert!(
                    sim.entities()
                        .get(id)
                        .is_some_and(|entity| entity.passenger_role().is_inside_transport()),
                    "{passenger} boards the IFV"
                );
            }
            let text = tactical_world_tip_text(
                runtime.view(),
                &runtime.resources.rules,
                Some(&csf),
                world,
                false,
            );
            assert_eq!(text, expected, "passenger {passenger:?}");
        }
    }

    struct MappedTipFixture {
        runtime: crate::sim::runtime::SimRuntime,

        csf: crate::assets::csf_file::CsfFile,
        entity_id: u64,
        world: (f32, f32),
    }

    fn mapped_tip_fixture(
        type_id: &str,
        owner_name: &str,
        viewer_name: &str,
        patch: Option<&crate::rules::ini_parser::IniFile>,
    ) -> Option<MappedTipFixture> {
        let retail = match patch {
            Some(patch) => {
                crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
                    "XMP03T4.MAP",
                    patch,
                )
            }
            None => crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP"),
        }?;
        let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        let (mut csf, _) =
            crate::assets::csf_file::CsfFile::load_active(assets.ships_ares(), |name| {
                assets.get_ref(name)
            })
            .expect("physical retail CSF");
        crate::i18n::load_mod_strings(|name| assets.get(name));
        crate::i18n::apply(&mut csf);
        Some(mapped_tip_fixture_with_rules(
            type_id,
            owner_name,
            viewer_name,
            retail.rules,
            csf,
        ))
    }

    fn mapped_tip_fixture_with_rules(
        type_id: &str,
        owner_name: &str,
        viewer_name: &str,
        rules: crate::rules::ruleset::RuleSet,
        csf: crate::assets::csf_file::CsfFile,
    ) -> MappedTipFixture {
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::with_seed(0x4AE4_F000);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern(owner_name);
        let viewer = sim.intern(viewer_name);
        sim.houses_mut_for_test()
            .register(HouseState::new(viewer, 0, None, true, 50_000, 10));
        if owner != viewer {
            sim.houses_mut_for_test()
                .register(HouseState::new(owner, 1, None, false, 50_000, 10));
        }
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        sim.fog_mut_for_test()
            .reveal_cells_for_owner(viewer, (0..32).flat_map(|y| (0..32).map(move |x| (x, y))));
        // Admitted, mapped constructor prior. Paid production is a separate
        // witness; this test exercises the actual text/pick owners. Stock E2
        // begins native Infantry+6D9 clear (517A98), with Nominal absent/false.
        // Stock HTNK's TurretCount=0 bypasses Unit746B20's name formatter.
        let entity_id = sim
            .spawn_object(type_id, owner_name, 14, 14, 0, &rules)
            .unwrap();
        let entity = sim.entities().get(entity_id).unwrap();
        assert_eq!(entity.owner(), owner);
        assert_eq!(
            entity.seldom.discovery.owned_by_current_house(),
            owner == viewer
        );
        assert!(
            !sim.entities()
                .cloak(entity_id)
                .is_some_and(|cloak| cloak.is_fully_cloaked())
        );
        let world = crate::render::locomotor_visual::screen_position(
            sim.entities().get(entity_id).unwrap(),
            crate::render::locomotor_visual::HighTerrainLift::Native,
        );

        let order =
            crate::app::presentation::instances::tactical_entity_encounter_order(&sim, None);
        assert_eq!(
            crate::app::input::entity_pick::pick_entity_at_point(
                sim.entities(),
                &order,
                Some(sim.fog()),
                Some(viewer_name),
                world.0,
                world.1,
                Some(sim.interner()),
                sim.resolved_terrain(),
            ),
            Some(entity_id),
            "fixture must reach the same ordinary picker before testing the text"
        );
        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;
        MappedTipFixture {
            runtime,

            csf,
            entity_id,
            world,
        }
    }

    fn assert_mapped_tip_uses_retail_ui_name_and_clears_after_limbo(
        type_id: &str,
        owner_name: &str,
        viewer_name: &str,
        native_name_body: &str,
    ) {
        use crate::sim::world::UninitContext;

        let Some(MappedTipFixture {
            mut runtime,

            csf,
            entity_id,
            world,
        }) = mapped_tip_fixture(type_id, owner_name, viewer_name, None)
        else {
            return;
        };
        let name_key = runtime
            .resources
            .rules
            .object(type_id)
            .unwrap()
            .ui_name
            .as_deref()
            .unwrap();
        let expected = csf.text(name_key).into_owned();
        assert!(!expected.is_empty());
        let prior_hash = runtime.simulation.state_hash();
        let text = tactical_world_tip_text(
            runtime.view(),
            &runtime.resources.rules,
            Some(&csf),
            world,
            false,
        );
        assert_eq!(
            text, expected,
            "mapped {type_id} owned by {owner_name}, viewed by {viewer_name}: {native_name_body} returns Type+60"
        );
        assert_eq!(
            runtime.simulation.state_hash(),
            prior_hash,
            "text resolution preserves canonical state and Scenario RNG"
        );

        let mut tips = crate::ui::tooltips::TooltipService::new();
        let region = |text| TipRegion::new(ID_TACTICAL_TIP, TipRect::new(0, 0, 100, 100), text);
        tips.sync_regions(&[region(text)]);
        tips.on_mouse_move(20, 20, 0);
        tips.poll(1000);
        assert_eq!(tips.active().unwrap().text, expected);
        runtime
            .simulation
            .techno_limbo_with_context(entity_id, UninitContext::new(&runtime.resources.rules));
        let text = tactical_world_tip_text(
            runtime.view(),
            &runtime.resources.rules,
            Some(&csf),
            world,
            false,
        );
        assert!(text.is_empty(), "the live picker must drop a Limbo object");
        tips.sync_regions(&[region(text)]);
        assert!(
            tips.active().is_none(),
            "the existing region must discard the old name"
        );
    }

    #[test]
    fn cameo_tip_splits_every_space_including_the_formats_own() {
        // gamemd rewrites every 0x20 in the formatted buffer as 0x0A, so the
        // name breaks per word AND the price lands on its own line.
        assert_eq!(
            cameo_tip_text(
                Some(RETAIL_MONEY_FORMAT_2),
                "Grizzly Battle Tank",
                Some(700)
            ),
            "Grizzly\nBattle\nTank\n$700"
        );
        assert_eq!(
            cameo_tip_text(Some(RETAIL_MONEY_FORMAT_2), "Tesla Reactor", Some(600)),
            "Tesla\nReactor\n$600"
        );
    }

    #[test]
    fn superweapon_money_tooltip_keeps_stock_and_reward_names_verbatim() {
        for amount in [0, 500] {
            assert_eq!(
                superweapon_money_tip(Some("%s $%d"), "Stock Power", amount),
                "Stock Power"
            );
        }
    }

    #[test]
    fn disabled_tip_appends_the_parenthesised_csf_word() {
        assert_eq!(
            format_csf(
                TIP_DISABLED_FORMAT,
                &[CsfArg::Str("Structures Tab"), CsfArg::Str("Disabled")]
            ),
            "Structures Tab\n(Disabled)"
        );
    }

    #[test]
    fn left_sw_bar_slot_tip_wins_over_tactical_and_panel_blocks_gaps() {
        let mut tips = crate::ui::tooltips::TooltipService::new();
        let slot_label = left_sw_bar_tip_label("Nuclear Strike", Some(2));
        assert_eq!(slot_label, "Nuclear Strike #2");
        assert_eq!(left_sw_bar_tip_label("Paradrop", None), "Paradrop");
        tips.sync_regions(&[
            TipRegion::new(
                LEFT_SW_BAR_TIP_ID_BASE,
                TipRect::new(10, 100, 45, 36),
                superweapon_money_tip(Some(RETAIL_MONEY_FORMAT_2), &slot_label, 0),
            ),
            TipRegion::new(
                LEFT_SW_BAR_PANEL_TIP_ID,
                TipRect::new(4, 80, 120, 200),
                String::new(),
            ),
            TipRegion::new(
                LEFT_SW_BAR_TOGGLE_TIP_ID,
                TipRect::new(124, 150, 16, 42),
                String::new(),
            ),
            TipRegion::new(
                ID_TACTICAL_TIP,
                TipRect::new(0, 0, 1112, 720),
                "Battlefield Tank".to_owned(),
            ),
        ]);
        // Hover over slot -> shows left bar tip, never battlefield tip behind it.
        tips.on_mouse_move(25, 115, 0);
        tips.poll(crate::ui::tooltips::TOOLTIP_DELAY_MS);
        let active = tips.active().expect("left bar slot tooltip");
        assert_eq!(active.id, LEFT_SW_BAR_TIP_ID_BASE);
        assert_eq!(active.text, "Nuclear Strike #2");

        // Hover over inter-slot panel gap -> panel blocker suppresses battlefield tip.
        tips.on_mouse_move(70, 150, 2000);
        tips.poll(2000 + crate::ui::tooltips::TOOLTIP_DELAY_MS);
        assert!(
            tips.active().is_none(),
            "panel background must suppress tactical tooltips beneath it"
        );

        // Hover over collapse tab / edge pill -> toggle blocker suppresses battlefield tip.
        tips.on_mouse_move(130, 170, 3000);
        tips.poll(3000 + crate::ui::tooltips::TOOLTIP_DELAY_MS);
        assert!(
            tips.active().is_none(),
            "toggle tab / edge pill must suppress tactical tooltips beneath it"
        );

        // Hover outside left bar -> battlefield tip resumes normally.
        tips.on_mouse_move(300, 300, 4000);
        tips.poll(4000 + crate::ui::tooltips::TOOLTIP_DELAY_MS);
        let active = tips.active().expect("battlefield tooltip outside bar");
        assert_eq!(active.id, ID_TACTICAL_TIP);
        assert_eq!(active.text, "Battlefield Tank");
    }

    #[test]
    fn retail_tooltip_placement_slides_x_flips_y_splits_panes_and_holds_sticky_size() {
        use crate::ui::field_layout::TooltipPlace;

        assert_eq!(TooltipPlace::ORIGINAL.x, 0);
        assert_eq!(TooltipPlace::ORIGINAL.y, 16);

        // X slides flush with the right edge instead of jumping left of cursor.
        assert_eq!(place_tip_x(600.0, 0.0, 100.0, 0.0, 632.0), 532.0);
        assert_eq!(place_tip_x(200.0, 0.0, 100.0, 0.0, 632.0), 200.0);

        // Y flips directly above cursor (cursor - size), without subtracting offset twice.
        assert_eq!(place_tip_y(580.0, 16.0, 40.0, 0.0, 600.0), 540.0);
        assert_eq!(place_tip_y(100.0, 16.0, 40.0, 0.0, 600.0), 116.0);

        // Tactical vs sidebar pane selection splits at the sidebar boundary.
        let tactical = Some(TipRect::new(0, 0, 632, 600));
        assert_eq!(
            tooltip_surface_region([400, 300], 800.0, 600.0, tactical, false),
            [0.0, 0.0, 632.0, 600.0]
        );
        assert_eq!(
            tooltip_surface_region([700, 300], 800.0, 600.0, tactical, false),
            [632.0, 0.0, 168.0, 600.0]
        );
        assert_eq!(
            tooltip_surface_region([700, 300], 800.0, 600.0, tactical, true),
            [0.0, 0.0, 800.0, 600.0]
        );

        // Sticky high-water size persists across same-tip updates and clears on hide.
        let mut tips = TooltipService::new();
        tips.sync_regions(&[TipRegion::corner_anchored(
            CAMEO_TIP_ID_BASE,
            TipRect::new(720, 200, 60, 48),
            "Grizzly Battle Tank\n$700".to_owned(),
        )]);
        tips.on_mouse_move(730, 210, 0);
        tips.poll(crate::ui::tooltips::TOOLTIP_DELAY_MS);
        let active = tips.active().expect("cameo tooltip active");
        assert_eq!(active.anchor_rect, Some(TipRect::new(720, 200, 60, 48)));
        assert_eq!(tips.record_sticky_size(120, 42), [120, 42]);
        assert_eq!(tips.record_sticky_size(80, 20), [120, 42]);
        tips.on_button(2000);
        assert!(tips.active().is_none());
        assert_eq!(tips.record_sticky_size(80, 20), [80, 20]);

        // Hidden cursor suppresses static-label tips through dynamic_tip_text.
        let mut hidden = CursorVisibility::default();
        hidden.apply_input_lock(true, false);
        assert!(!hidden.is_visible());
        assert_eq!(dynamic_tip_text(hidden, || "Repair".to_owned()), "");
    }

    #[test]
    fn cameo_corner_anchoring_uses_current_size_and_phobos_sw_bar_precedes_tactical_tip() {
        use crate::ui::field_layout::TooltipPlace;

        let font = crate::render::bit_font::tests::make_test_font(&[], 8);
        let region = [632.0, 0.0, 168.0, 600.0];
        let mut hud = TextHud::default();
        let text = "Tank";
        let (layout, _) = size_tip_box(&font, text, region[2] as u32);
        let current_w = layout.width as f32 + TIP_BOX_PAD[0];
        let current_h = layout.height as f32 + TIP_BOX_PAD[1];

        // Basic draw_tooltip smoke check (keeps helper exercised in tests).
        let (basic_fill, _, _) = draw_tooltip(
            &font,
            text,
            [700, 100],
            region,
            [1.0, 1.0, 1.0],
            [0.0, 0.0],
            true,
            TooltipPlace::ORIGINAL,
            &mut hud,
        );
        assert_eq!(basic_fill.len(), 1);

        // Right/bottom quadrant cameo anchor uses current wrapped width/height
        // (owner - current + 5), not an inflated sticky high-water size.
        let owner_rb = TipRect::new(740, 400, 60, 48);
        let (rb_fill, _, _) = draw_tooltip_with_metrics(
            &font,
            text,
            [760, 420],
            region,
            [1.0, 1.0, 1.0],
            [0.0, 0.0],
            true,
            TooltipPlace::ORIGINAL,
            Some(owner_rb),
            |_w, _h| [150, 80],
            &mut hud,
        );
        assert_eq!(rb_fill[0].position[0], owner_rb.x as f32 - current_w + 5.0);
        assert_eq!(rb_fill[0].position[1], owner_rb.y as f32 - current_h + 5.0);

        // Left/top quadrant cameo anchor snaps to owner.x + owner.w - 5, owner.y + owner.h - 5.
        let owner_lt = TipRect::new(640, 100, 60, 48);
        let (lt_fill, _, _) = draw_tooltip_with_metrics(
            &font,
            text,
            [660, 120],
            region,
            [1.0, 1.0, 1.0],
            [0.0, 0.0],
            true,
            TooltipPlace::ORIGINAL,
            Some(owner_lt),
            |w, h| [w, h],
            &mut hud,
        );
        assert_eq!(lt_fill[0].position[0], (owner_lt.x + owner_lt.w - 5) as f32);
        assert_eq!(lt_fill[0].position[1], (owner_lt.y + owner_lt.h - 5) as f32);

        // Phobos SW sidebar slot registered ahead of ID_TACTICAL_TIP wins over battlefield tip.
        let mut tips = TooltipService::new();
        tips.sync_regions(&[
            TipRegion::new(
                SW_SIDEBAR_TIP_ID_BASE,
                TipRect::new(10, 100, 60, 48),
                "Iron Curtain".to_owned(),
            ),
            TipRegion::new(
                ID_TACTICAL_TIP,
                TipRect::new(0, 0, 632, 600),
                "Battlefield Tank".to_owned(),
            ),
        ]);
        tips.on_mouse_move(25, 115, 0);
        tips.poll(crate::ui::tooltips::TOOLTIP_DELAY_MS);
        let active = tips.active().expect("Phobos SW sidebar tip must win");
        assert_eq!(active.id, SW_SIDEBAR_TIP_ID_BASE);
        assert_eq!(active.text, "Iron Curtain");
    }
}
