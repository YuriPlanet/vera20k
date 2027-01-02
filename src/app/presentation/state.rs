//! Match presentation owner (F12 `MatchPresentationState`): the per-match GPU
//! atlas set, the software cursor, and the map-view data the render paths read
//! each frame (terrain/overlay/waypoint/tag projections, house colors, and the
//! transient lighting view).
//!
//! Map-load handoff replaces per-map resources; the presentation owner remains
//! allocated while the shell is active.
//! Process-lifetime GPU objects live in `app::renderer_state::RendererState`.

use std::collections::HashMap;

use crate::app::presentation::state_owners::{
    HouseColorPresentation, MapTerrainPresentation, MatchAtlases, MatchDisplayToggles,
    MatchEffectsPresentation, MatchHudTrees, RadarPresentation, SidebarPresentation,
    SuperTimersPresentation, WorldAtlasInstall,
};
use crate::app::strings::Strings;
use crate::map::houses::HouseColorMap;
use crate::rules::house_colors::{HouseColorIndex, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF};
use crate::ui::sidebar::SidebarChromeLayoutSpec;

/// Plain-data startup inputs for constructing [`MatchPresentationState`].
pub struct MatchPresentationInit {
    pub high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift,
    pub sidebar_layout_spec: SidebarChromeLayoutSpec,
    pub tooltips: crate::ui::tooltips::TooltipService,
    pub in_game_options: crate::ui::shell::in_game_options_state::InGameOptionsState,
    pub target_lines: crate::app::presentation::target_lines::TargetLineState,
    pub digital_display_enabled: bool,
    pub show_placement_preview: bool,
    #[cfg(feature = "phobos")]
    pub show_flash_on_selecting: bool,
    pub show_power_plant_enhancer_range: bool,
    /// Phobos `[Phobos] ShowWeedsCounter`: the client half of the sidebar
    /// weed total.
    pub show_weeds_counter: bool,
    /// Phobos `[Phobos] TypeSelectUseIFVMode`: the client half of per-mode
    /// IFV type selection.
    pub type_select_use_ifv_mode: bool,
    /// Phobos `[Phobos] HideLaserTrailEffects`: client-global switch that
    /// suppresses LaserTrails whose type has `IsHideable=yes`, default `false`.
    pub hide_laser_trail_effects: bool,
    /// Phobos `[Phobos] PriorityDeployFiltering=`, default `yes`.
    pub priority_deploy_filtering: bool,
    pub superweapon_sidebar_required_significance: i32,
    pub software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    pub ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
}

/// Disjoint presentation borrows for `SelectionCtx` / `CommandBus` construction.
pub struct SelectionPresentationMut<'a> {
    pub sidebar_layout_spec: &'a SidebarChromeLayoutSpec,
    pub house_color_map: &'a HouseColorMap,
    pub show_flash_on_selecting: bool,
    pub beacons: &'a mut crate::app::match_runtime::beacons::BeaconManager,
    pub gadgets: &'a mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    pub target_lines: &'a mut crate::app::presentation::target_lines::TargetLineState,
}

/// Disjoint presentation borrows for the per-tick simulation frame boundary.
pub struct TickBoundaryPresentationMut<'a> {
    pub minimap: Option<&'a mut crate::render::radar::minimap::MinimapRenderer>,
    pub has_radar: &'a mut bool,
    pub radar_anim: Option<&'a mut crate::render::radar::anim::RadarAnimState>,
    pub flying_credits: &'a mut super::flying_credits::FlyingCredits,
    pub kratos_damage_text: &'a mut super::kratos_damage_text::KratosDamageText,
    pub scenario_pause: &'a mut crate::app::match_runtime::scenario_pause::ScenarioPauseClock,
    pub sidebar_projection: &'a mut crate::app::sidebar_projection::SidebarProjectionState,
}

pub struct MatchPresentationState {
    atlases: MatchAtlases,
    map_view: MapTerrainPresentation,
    colors: HouseColorPresentation,
    radar: RadarPresentation,
    sidebar: SidebarPresentation,
    super_timers: SuperTimersPresentation,
    effects: MatchEffectsPresentation,
    toggles: MatchDisplayToggles,
    huds: MatchHudTrees,
    /// Shared tooltip service (study S1) — the model is clock-injected; only
    /// `input::tooltips` reads the wall clock.
    tooltips: crate::ui::tooltips::TooltipService,
    /// Last tactical tooltip text answered with the world home.
    tactical_tip_cache: crate::app::input::tooltips::TacticalTipCache,
    /// Client-local placed and received multiplayer beacons, kept outside the
    /// simulation hash and saved games.
    beacons: crate::app::match_runtime::beacons::BeaconManager,
    /// VERA’s local radar fields, controls and estimated contacts.
    radar_coverage: super::radar_coverage::RadarCoverage,
    fog_memory: super::fog_memory::BuildingMemory,
    unit_panel: super::unit_panel::UnitPanel,
    /// Where the players sharing the local House point, as they last sent
    /// it, kept outside the simulation too.
    teammate_cursors: crate::app::match_runtime::teammate_cursors::TeammateCursors,
    /// Shared dialog/chrome controller (`in_game_chrome`, `ui_modules`, and
    /// scenario modal dialogs that share it).
    dialog_ui: crate::ui::shell::controller::DialogController,
    /// Native Techno+3CA waterline cache, captured by drawing and retained in
    /// the snapshot presentation supplement rather than simulation authority.
    /// A `RefCell`: the unit visitor writes it while the Display-order
    /// visitors share the match (`build_world_instances`).
    sinking_waterlines: std::cell::RefCell<crate::render::sinking::SinkingWaterlines>,
    /// PALETTE.PAL as `ensure_surface_palette` parsed it; a world install empties it.
    surface_palette: Option<crate::assets::pal_file::Palette>,
    /// Ares DisplayCredits labels, admitted at the tick boundary and stepped on render.
    flying_credits: super::flying_credits::FlyingCredits,
    /// Kratos DamageText rolling numbers, admitted at the tick boundary and
    /// drawn on render.
    kratos_damage_text: super::kratos_damage_text::KratosDamageText,
    /// Native process-lived FPS counter and detail hysteresis, never sim state.
    /// A `RefCell`: the particle, overlay-anim and light draws step it while
    /// they read the presentation through `&`.
    detail: std::cell::RefCell<super::detail::DetailState>,
    /// Phobos placement preview SHP cache for the current placing type.
    placement_preview_art: super::placement_preview::PlacementPreviewArt,
    /// Building-placement perimeter grid geometry reused across draw frames.
    build_perimeter: super::build_perimeter::BuildPerimeterCache,
    /// The upgrade symbols' gain pop-ups (`upgrade_icons`).
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    upgrade_gains: super::upgrade_icons::UpgradeGains,
}

impl MatchPresentationState {
    pub fn new(init: MatchPresentationInit) -> Self {
        Self {
            atlases: MatchAtlases::new(init.software_cursor, init.ra2_shell_cursor),
            map_view: MapTerrainPresentation::default(),
            colors: HouseColorPresentation::default(),
            radar: RadarPresentation::default(),
            sidebar: SidebarPresentation::new(
                init.sidebar_layout_spec,
                init.superweapon_sidebar_required_significance,
            ),
            super_timers: SuperTimersPresentation::default(),
            effects: MatchEffectsPresentation::new(init.high_terrain_lift, init.target_lines),
            toggles: MatchDisplayToggles::new(
                init.in_game_options,
                init.digital_display_enabled,
                init.show_placement_preview,
                #[cfg(feature = "phobos")]
                init.show_flash_on_selecting,
                init.show_power_plant_enhancer_range,
                init.show_weeds_counter,
                init.type_select_use_ifv_mode,
                init.hide_laser_trail_effects,
                init.priority_deploy_filtering,
            ),
            huds: MatchHudTrees::new(),
            tooltips: init.tooltips,
            tactical_tip_cache: Default::default(),
            beacons: Default::default(),
            radar_coverage: Default::default(),
            fog_memory: Default::default(),
            unit_panel: Default::default(),
            teammate_cursors: Default::default(),
            dialog_ui: Default::default(),
            sinking_waterlines: Default::default(),
            surface_palette: Default::default(),
            flying_credits: Default::default(),
            kratos_damage_text: Default::default(),
            detail: Default::default(),
            placement_preview_art: Default::default(),
            build_perimeter: Default::default(),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            upgrade_gains: Default::default(),
        }
    }

    pub fn atlases(&self) -> &MatchAtlases {
        &self.atlases
    }

    pub fn atlases_mut(&mut self) -> &mut MatchAtlases {
        &mut self.atlases
    }

    /// Install the shell cursors built after the first frame.
    pub fn install_shell_cursors(
        &mut self,
        software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
        ra2_shell_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    ) {
        self.atlases
            .install_shell_cursors(software_cursor, ra2_shell_cursor);
    }

    pub fn map_view(&self) -> &MapTerrainPresentation {
        &self.map_view
    }

    pub fn map_view_mut(&mut self) -> &mut MapTerrainPresentation {
        &mut self.map_view
    }

    pub fn colors(&self) -> &HouseColorPresentation {
        &self.colors
    }

    pub fn colors_mut(&mut self) -> &mut HouseColorPresentation {
        &mut self.colors
    }

    pub fn radar(&self) -> &RadarPresentation {
        &self.radar
    }

    pub fn radar_mut(&mut self) -> &mut RadarPresentation {
        &mut self.radar
    }

    pub fn sidebar(&self) -> &SidebarPresentation {
        &self.sidebar
    }

    pub fn sidebar_mut(&mut self) -> &mut SidebarPresentation {
        &mut self.sidebar
    }

    pub(crate) fn super_timers(&self) -> &SuperTimersPresentation {
        &self.super_timers
    }

    pub fn super_timers_mut(&mut self) -> &mut SuperTimersPresentation {
        &mut self.super_timers
    }

    pub fn effects(&self) -> &MatchEffectsPresentation {
        &self.effects
    }

    pub fn effects_mut(&mut self) -> &mut MatchEffectsPresentation {
        &mut self.effects
    }

    pub fn toggles(&self) -> &MatchDisplayToggles {
        &self.toggles
    }

    pub fn toggles_mut(&mut self) -> &mut MatchDisplayToggles {
        &mut self.toggles
    }

    pub(crate) fn huds(&self) -> &MatchHudTrees {
        &self.huds
    }

    pub(crate) fn huds_mut(&mut self) -> &mut MatchHudTrees {
        &mut self.huds
    }

    pub fn tooltips(&self) -> &crate::ui::tooltips::TooltipService {
        &self.tooltips
    }

    pub fn tooltips_mut(&mut self) -> &mut crate::ui::tooltips::TooltipService {
        &mut self.tooltips
    }

    pub(crate) fn tactical_tip_cache(&self) -> &crate::app::input::tooltips::TacticalTipCache {
        &self.tactical_tip_cache
    }

    pub fn beacons(&self) -> &crate::app::match_runtime::beacons::BeaconManager {
        &self.beacons
    }

    pub fn beacons_mut(&mut self) -> &mut crate::app::match_runtime::beacons::BeaconManager {
        &mut self.beacons
    }

    pub fn reset_beacons(&mut self) {
        self.beacons = Default::default();
    }

    pub fn radar_coverage(&self) -> &super::radar_coverage::RadarCoverage {
        &self.radar_coverage
    }

    pub fn radar_coverage_mut(&mut self) -> &mut super::radar_coverage::RadarCoverage {
        &mut self.radar_coverage
    }

    pub(super) fn fog_memory(&self) -> &super::fog_memory::BuildingMemory {
        &self.fog_memory
    }

    pub(super) fn fog_memory_mut(&mut self) -> &mut super::fog_memory::BuildingMemory {
        &mut self.fog_memory
    }

    pub fn unit_panel(&self) -> &super::unit_panel::UnitPanel {
        &self.unit_panel
    }

    pub(super) fn unit_panel_mut(&mut self) -> &mut super::unit_panel::UnitPanel {
        &mut self.unit_panel
    }

    pub fn cancel_unit_panel_gesture(&mut self) {
        self.unit_panel.cancel_control_gesture();
    }

    pub fn take_unit_panel_action(&mut self) -> Option<super::unit_panel::Action> {
        self.unit_panel.take_action()
    }

    pub fn unit_panel_button(&mut self, at: (f32, f32), button: usize, pressed: bool) -> bool {
        self.unit_panel
            .control_button(at, button, pressed, &mut self.radar_coverage)
    }

    pub fn unit_panel_motion(&mut self, at: (f32, f32)) {
        self.unit_panel.control_motion(at, &mut self.radar_coverage);
    }

    pub(super) fn draw_unit_panel(
        &mut self,
        frame: crate::ui::sidebar::SidebarFrame,
        input: &crate::app::input::state::MatchInputState,
        font: &crate::render::bit_font::BitFont,
        modules: Option<&crate::app::ui_modules::UiModules>,
    ) {
        let factory = self.sidebar().per_factory_bar().occupied_area();
        let gui = self.dialog_ui.gui();
        self.unit_panel.reserve_panels(
            factory
                .into_iter()
                .chain(modules.into_iter().flat_map(|ui| ui.panel_rects(gui))),
        );
        self.unit_panel
            .draw(frame, input, font, &self.radar_coverage);
    }

    pub fn teammate_cursors(
        &self,
    ) -> &crate::app::match_runtime::teammate_cursors::TeammateCursors {
        &self.teammate_cursors
    }

    pub fn teammate_cursors_mut(
        &mut self,
    ) -> &mut crate::app::match_runtime::teammate_cursors::TeammateCursors {
        &mut self.teammate_cursors
    }

    pub fn reset_teammate_cursors(&mut self) {
        self.teammate_cursors = Default::default();
    }

    pub fn dialog_ui(&self) -> &crate::ui::shell::controller::DialogController {
        &self.dialog_ui
    }

    pub fn dialog_ui_mut(&mut self) -> &mut crate::ui::shell::controller::DialogController {
        &mut self.dialog_ui
    }

    pub fn reset_dialog_ui(&mut self) {
        self.dialog_ui = Default::default();
    }

    pub fn saved_waterlines(&self) -> Vec<(u64, i16)> {
        self.sinking_waterlines.borrow().saved()
    }

    pub fn restore_waterlines(&mut self, rows: Vec<(u64, i16)>) {
        self.sinking_waterlines.get_mut().restore(rows);
    }

    pub fn clear_waterlines(&mut self) {
        self.sinking_waterlines.get_mut().clear();
    }

    pub(crate) fn retain_frame_waterlines(&self, frame: &super::frame::PresentationFrame) {
        self.sinking_waterlines
            .borrow_mut()
            .retain(|id| frame.contains(id));
    }

    pub(crate) fn unit_waterline(
        &self,
        id: u64,
        sinking: bool,
        raster_bottom: Option<i32>,
    ) -> Option<i16> {
        self.sinking_waterlines
            .borrow_mut()
            .unit_draw(id, sinking, raster_bottom)
    }

    pub(crate) fn flying_credits(&self) -> &super::flying_credits::FlyingCredits {
        &self.flying_credits
    }

    pub fn flying_credits_mut(&mut self) -> &mut super::flying_credits::FlyingCredits {
        &mut self.flying_credits
    }

    pub fn damage_text(&self) -> &super::kratos_damage_text::KratosDamageText {
        &self.kratos_damage_text
    }

    pub fn damage_text_mut(&mut self) -> &mut super::kratos_damage_text::KratosDamageText {
        &mut self.kratos_damage_text
    }

    pub fn detail(&self) -> std::cell::Ref<'_, super::detail::DetailState> {
        self.detail.borrow()
    }

    pub fn detail_mut(&self) -> std::cell::RefMut<'_, super::detail::DetailState> {
        self.detail.borrow_mut()
    }

    pub(crate) fn detail_cell(&self) -> &std::cell::RefCell<super::detail::DetailState> {
        &self.detail
    }

    pub(crate) fn placement_preview_art(&self) -> &super::placement_preview::PlacementPreviewArt {
        &self.placement_preview_art
    }

    pub(super) fn build_perimeter_geometry<'a>(
        &'a mut self,
        obj: &crate::rules::object_type::ObjectType,
        provider_cells: &[(u16, u16)],
        map_width: u16,
        map_height: u16,
    ) -> super::build_perimeter::PerimeterGeometry<'a> {
        self.build_perimeter
            .geometry(obj, provider_cells, map_width, map_height)
    }

    /// The upgrade symbols' gain pop-ups.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn upgrade_gains(&self) -> &super::upgrade_icons::UpgradeGains {
        &self.upgrade_gains
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn upgrade_gains_mut(&mut self) -> &mut super::upgrade_icons::UpgradeGains {
        &mut self.upgrade_gains
    }

    pub(crate) fn placement_preview_build_parts_mut(
        &mut self,
    ) -> (
        &mut super::placement_preview::PlacementPreviewArt,
        &MapTerrainPresentation,
    ) {
        (&mut self.placement_preview_art, &self.map_view)
    }

    // -- Frequently-used narrow shortcuts and multi-sub-owner domain operations --

    pub fn sidebar_layout_spec(&self) -> &SidebarChromeLayoutSpec {
        self.sidebar.layout_spec()
    }

    pub fn house_color_map(&self) -> &HouseColorMap {
        self.colors.house_color_map()
    }

    pub fn house_colors_and_gadgets_mut(
        &mut self,
    ) -> (
        &HouseColorMap,
        &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) {
        (self.colors.house_color_map(), self.sidebar.gadgets_mut())
    }

    pub fn in_game_options(
        &self,
    ) -> &crate::ui::shell::in_game_options_state::InGameOptionsState {
        self.toggles.in_game_options()
    }

    pub fn in_game_options_mut(
        &mut self,
    ) -> &mut crate::ui::shell::in_game_options_state::InGameOptionsState {
        self.toggles.in_game_options_mut()
    }

    /// Cached [`PresentationFrame`] for `host` (frozen while lent, lazily
    /// captured when home and never stale across writes).
    pub fn frame(
        &self,
        host: &crate::app::match_runtime::sim_host::SimHost,
    ) -> Option<std::sync::Arc<super::frame::PresentationFrame>> {
        self.effects.frame_cache().frame(host)
    }

    /// Capture the current home frame before a draw (and the debug world copy).
    pub(crate) fn ensure_frame(
        &mut self,
        host: &mut crate::app::match_runtime::sim_host::SimHost,
    ) {
        self.effects.frame_cache_mut().ensure_frame(host);
    }

    /// Ask for optional data before drawing or lending the world.
    pub fn request_frame_data(
        &mut self,
        host: &crate::app::match_runtime::sim_host::SimHost,
        input: &crate::app::input::state::MatchInputState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        actor: Option<u64>,
    ) {
        let placement =
            settings.effective_build_perimeter() && input.building_placement_issuer().is_some();
        self.effects
            .frame_cache_mut()
            .request(host, placement, input.planning().active(), actor);
    }

    /// Explicitly retire any cached presentation frame when a world is removed.
    pub fn retire_frame(&mut self) {
        self.effects.frame_cache_mut().retire_frame();
    }

    /// Prepare the presentation frame and world copy before lending a tick.
    pub fn prepare_lend(
        &mut self,
        host: &mut crate::app::match_runtime::sim_host::SimHost,
    ) -> crate::app::match_runtime::sim_host::LendPreparation {
        self.effects.frame_cache_mut().prepare_lend(host)
    }

    /// Reset transient effects, caches, super timers, and detail hysteresis for
    /// an incoming scenario load.
    pub fn reset_for_world_load(
        &mut self,
        detail_rules: Option<&crate::rules::ruleset::sections::DetailRules>,
    ) {
        self.effects.reset_for_load();
        // Fresh starts and saved games can both reuse house and object IDs.
        self.radar_coverage.reset();
        self.fog_memory = Default::default();
        self.unit_panel = Default::default();
        self.flying_credits.clear_on_load();
        self.kratos_damage_text.clear_on_load();
        if let Some(detail) = detail_rules {
            self.detail.get_mut().configure_normal(detail);
        }
        self.super_timers.reset_for_load();
        self.surface_palette = None;
        self.placement_preview_art.reset();
        self.build_perimeter.clear();
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.upgrade_gains = Default::default();
        }
    }

    /// Draw `sim`, another frame of the same match, as an ordinary load of it
    /// would. Frames change the overlay list and the lighting step by step, so a
    /// jump leaves them at the frame it came from.
    pub fn draw_replaced_world(&mut self, sim: &crate::sim::world::Simulation) {
        if let Some(overlays) = sim.overlay_grid() {
            let entries = overlays.occupied_entries();
            self.map_view_mut()
                .overlays_mut()
                .replace_from_source(entries);
        }
        self.clear_waterlines();
        if let Some(shroud) = self.atlases.shroud_buffer_mut() {
            shroud.mark_stale();
        }
        let detail_level = self.in_game_options().detail_level;
        if let Some(terrain) = sim.resolved_terrain() {
            let lighting = self.effects_mut().lighting_mut();
            lighting.follow_replaced_world(terrain, sim, detail_level);
        }
    }

    /// Install incoming world GPU atlases atomically, resetting growth/check
    /// and the cached surface palette.
    pub fn install_world_atlases(&mut self, install: WorldAtlasInstall) {
        self.atlases.install_world_atlases(install);
        self.surface_palette = None;
    }

    /// Free outgoing map/entity GPU atlases before loading a new match.
    pub fn drop_outgoing_map_atlases(&mut self) {
        self.atlases.drop_world_map_atlases();
    }

    /// Free every outgoing match GPU allocation (world atlases, sidebar chrome,
    /// minimap, shroud, placement preview) before building a new match on
    /// Horizon's unified memory.
    #[cfg(target_os = "horizon")]
    pub fn drop_outgoing_match_gpu(&mut self) {
        self.atlases.drop_world_map_atlases();
        self.atlases.drop_secondary_match_gpu();
        self.radar.drop_device_art();
        self.placement_preview_art.reset();
    }

    /// Drop every GPU resource held outside `RendererState` on device loss.
    pub fn drop_device_art(&mut self) {
        self.atlases.drop_device_art();
        self.radar.drop_device_art();
        self.placement_preview_art.reset();
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.upgrade_gains = Default::default();
        }
    }

    /// Apply scenario-start presentation toggles and sync frame-cache status rows.
    pub fn apply_scenario_start_toggles(
        &mut self,
        host: &crate::app::match_runtime::sim_host::SimHost,
        superweapon_building_timers: bool,
        convenience_help: bool,
    ) {
        self.toggles
            .apply_scenario_start(superweapon_building_timers, convenience_help);
        self.effects
            .frame_cache_mut()
            .show_status_rows(host, convenience_help);
    }

    /// Flip convenience help and update the frame cache's status-row projection.
    pub fn toggle_convenience_help(
        &mut self,
        host: &crate::app::match_runtime::sim_host::SimHost,
    ) -> bool {
        let on = self.toggles.toggle_convenience_help();
        self.effects.frame_cache_mut().show_status_rows(host, on);
        on
    }

    /// Disjoint mutable borrows for `SelectionCtx` / `CommandBus` construction.
    pub fn selection_parts_mut(&mut self) -> SelectionPresentationMut<'_> {
        let (sidebar_layout_spec, gadgets) = self.sidebar.layout_spec_and_gadgets_mut();
        SelectionPresentationMut {
            sidebar_layout_spec,
            house_color_map: self.colors.house_color_map(),
            show_flash_on_selecting: self.toggles.show_flash_on_selecting(),
            beacons: &mut self.beacons,
            gadgets,
            target_lines: self.effects.target_lines_mut(),
        }
    }

    /// Disjoint borrows for `MatchState::context_order_ctx`.
    pub fn context_order_parts_mut(
        &mut self,
    ) -> (
        &SidebarChromeLayoutSpec,
        &HouseColorMap,
        &crate::app::types::PaintedAnchors,
        &mut crate::app::presentation::target_lines::TargetLineState,
    ) {
        let (anchors, target_lines) = self.effects.painted_anchors_and_target_lines_mut();
        (
            self.sidebar.layout_spec(),
            self.colors.house_color_map(),
            anchors,
            target_lines,
        )
    }

    /// Disjoint mutable effects alongside immutable house colors.
    pub fn effects_and_colors_mut(
        &mut self,
    ) -> (&mut MatchEffectsPresentation, &HouseColorPresentation) {
        (&mut self.effects, &self.colors)
    }

    /// Disjoint mutable borrows for `sim_tick_driver`'s frame client boundary.
    pub fn tick_boundary_parts_mut(&mut self) -> TickBoundaryPresentationMut<'_> {
        let (minimap, has_radar, radar_anim) = self.radar.tick_radar_parts_mut();
        TickBoundaryPresentationMut {
            minimap,
            has_radar,
            radar_anim,
            flying_credits: &mut self.flying_credits,
            kratos_damage_text: &mut self.kratos_damage_text,
            scenario_pause: self.effects.scenario_pause_mut(),
            sidebar_projection: self.sidebar.projection_mut(),
        }
    }

    /// Disjoint mutable borrows for beacon ping delivery.
    pub fn beacon_ping_parts_mut(
        &mut self,
    ) -> (
        &mut crate::app::match_runtime::beacons::BeaconManager,
        Option<&crate::render::beacon_art::BeaconArt>,
        &mut Option<crate::render::radar::minimap::MinimapRenderer>,
    ) {
        (
            &mut self.beacons,
            self.atlases.beacon_art(),
            self.radar.minimap_slot_mut(),
        )
    }

    /// Disjoint borrows for drawing the sidebar chrome and command bar on `dialog_ui`.
    pub(crate) fn sidebar_chrome_draw_parts_mut(
        &mut self,
    ) -> (
        &mut crate::ui::shell::controller::DialogController,
        &mut crate::app::presentation::sidebar_build::ChromePaint,
        &SidebarPresentation,
        &MatchAtlases,
    ) {
        (
            &mut self.dialog_ui,
            self.huds.chrome_paint_mut(),
            &self.sidebar,
            &self.atlases,
        )
    }

    /// Disjoint borrows for `chrome_input` mutating `in_game_chrome` + `dialog_ui`.
    pub(crate) fn chrome_and_dialog_ui_mut(
        &mut self,
    ) -> (
        &mut crate::ui::shell::controller::DialogController,
        &mut SidebarPresentation,
    ) {
        (&mut self.dialog_ui, &mut self.sidebar)
    }

    /// Disjoint borrows for `build_instances::prepare_minimap` playfield reconcile.
    #[allow(clippy::too_many_arguments, reason = "forwards minimap playfield reconcile inputs")]
    pub(crate) fn reconcile_minimap_playfield(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        runtime: Option<&crate::sim::runtime::SimRuntime>,
        overlay_data: &[crate::render::radar::minimap::MinimapOverlayDatum],
        playfield_bounds: Option<crate::map::playfield::PlayfieldBounds>,
        playfield_revision: u64,
    ) {
        if let (Some(minimap), Some(grid)) = (
            self.radar.minimap_mut(),
            self.map_view.terrain_grid(),
        ) {
            minimap.reconcile_playfield(
                gpu,
                grid,
                runtime.map(|runtime| {
                    crate::render::radar::current_cell::CurrentRadarCellAuthority::new(
                        runtime.simulation.resolved_terrain(),
                        runtime.simulation.overlay_grid(),
                        Some(&runtime.resources.rules),
                    )
                }),
                overlay_data,
                self.map_view.overlay_radar_colors(),
                self.map_view.theater_name(),
                playfield_bounds,
                playfield_revision,
            );
        }
    }

    /// Disjoint borrows for `build_instances::update_minimap`.
    pub(crate) fn minimap_update_parts_mut(
        &mut self,
    ) -> (
        &mut Option<crate::render::radar::minimap::MinimapRenderer>,
        &HouseColorPresentation,
        &MapTerrainPresentation,
        Option<&crate::render::beacon_art::BeaconArt>,
    ) {
        (
            self.radar.minimap_slot_mut(),
            &self.colors,
            &self.map_view,
            self.atlases.beacon_art(),
        )
    }

    /// Disjoint borrows for `build_instances::build_sidebar_instances` minimap quad + hud.
    pub(crate) fn minimap_and_hud_mut(
        &mut self,
    ) -> (
        &mut Option<crate::render::radar::minimap::MinimapRenderer>,
        &mut crate::app::presentation::picture_hud::AreaHud,
    ) {
        (self.radar.minimap_slot_mut(), self.huds.minimap_hud_mut())
    }

    /// Disjoint borrows for `build_instances` left SW bar build.
    pub(crate) fn left_sw_bar_build_parts_mut(
        &mut self,
    ) -> (
        &mut SidebarPresentation,
        &MatchAtlases,
    ) {
        (&mut self.sidebar, &self.atlases)
    }

    /// Disjoint borrows for `render/mod.rs` radial indicator & composite effect passes.
    pub(crate) fn effects_draw_parts_mut(
        &mut self,
    ) -> (
        &mut MatchEffectsPresentation,
        &HouseColorPresentation,
        &MatchDisplayToggles,
        &mut super::detail::DetailState,
        &mut super::flying_credits::FlyingCredits,
    ) {
        (
            &mut self.effects,
            &self.colors,
            &self.toggles,
            self.detail.get_mut(),
            &mut self.flying_credits,
        )
    }

    /// Disjoint borrows for `entity_atlases` miss check and growth start.
    pub(crate) fn atlas_sync_parts_mut(
        &mut self,
    ) -> (&mut MatchAtlases, &HouseColorPresentation, &MapTerrainPresentation) {
        (&mut self.atlases, &self.colors, &self.map_view)
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub fn radar_aperture(
        &self,
        frame: crate::ui::sidebar::SidebarFrame,
    ) -> Option<crate::ui::sidebar::Rect> {
        let view = self.sidebar.projection().view()?;
        Some(frame.rect_to_frame(view.layout.minimap_rect(self.sidebar.layout_spec())))
    }

    pub fn shell_cursor(&self) -> Option<&crate::app::presentation::render::SoftwareCursor> {
        self.atlases.shell_cursor()
    }

    /// Load PALETTE.PAL in gamemd's converted form once per world when assets are
    /// ready. A missing archive is not remembered, so a later draw can retry.
    pub fn ensure_surface_palette(
        &mut self,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) -> Option<&crate::assets::pal_file::Palette> {
        if self.surface_palette.is_none()
            && let Some(bytes) = assets.and_then(|a| a.get_ref("palette.pal"))
            && let Ok(palette) = crate::assets::pal_file::Palette::from_bytes(bytes)
        {
            self.surface_palette = Some(palette);
        }
        self.surface_palette.as_ref()
    }

    /// Cached converted PALETTE.PAL for per-frame readers (action lines, lasers,
    /// bolts and selected building brackets).
    pub(crate) fn surface_palette(&self) -> Option<&crate::assets::pal_file::Palette> {
        self.surface_palette.as_ref()
    }

    /// The house colours drawing reads: the relation colours while that
    /// toggle has a map, else each owner's player colour.
    pub(crate) fn effective_house_color_map(&self) -> &HouseColorMap {
        self.colors.effective_house_color_map()
    }

    /// The colour override the current toggle asks for, as `local_owner`
    /// sees it.
    pub fn colour_override(
        &self,
        sim: &crate::sim::world::Simulation,
        local_owner: Option<&str>,
        enemy_teams: &crate::rules::team_colors::EnemyTeamPalette,
    ) -> Option<HouseColorMap> {
        self.colors.colour_override(sim, local_owner, enemy_teams)
    }

    /// Publish `map` as the override drawing reads. The generation moves only
    /// when a colour changes, so a paused frame still repaints when the
    /// toggle flips.
    pub fn set_colour_override(&mut self, map: Option<HouseColorMap>) {
        self.colors.set_colour_override(map);
    }

    /// Whether Phobos `[Phobos] ShowWeedsCounter` is active.
    pub fn show_weeds_counter(&self) -> bool {
        self.toggles.show_weeds_counter()
    }

    /// Phobos `[Phobos] PriorityDeployFiltering=`: the deploy key's
    /// `LowDeployPriority` client switch.
    pub fn priority_deploy_filtering(&self) -> bool {
        self.toggles.priority_deploy_filtering()
    }

    /// Phobos `uimd.ini [Sidebar] WeedsCounter.*` for this match.
    pub fn weeds_counter_ui(&self) -> crate::rules::phobos_weeds_counter::WeedsCounterUi {
        self.toggles.weeds_counter_ui()
    }

    /// Install the loaded weeds-counter art.
    pub fn set_weeds_counter_ui(
        &mut self,
        ui: crate::rules::phobos_weeds_counter::WeedsCounterUi,
    ) {
        self.toggles.set_weeds_counter_ui(ui);
    }

    /// Whether Phobos `[Phobos] ShowFlashOnSelecting` is active (always `false`
    /// without the `phobos` feature).
    pub fn show_flash_on_selecting(&self) -> bool {
        self.toggles.show_flash_on_selecting()
    }
}

/// Each owner's colour under the relation-colours toggle, as `local_owner`
/// sees the houses: its own blue, its allies green, everyone else red.
/// Passive houses (civilians, tech buildings) and owners the world does not
/// know keep their own colour. `None` without a local house or for an
/// observer view (including a seated multiplayer observer house): observers
/// keep the players' own colours.
pub(crate) fn relation_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
) -> Option<HouseColorMap> {
    if sim.session().is_observer_view() {
        return None;
    }
    let local = local_owner?;
    if sim
        .interner()
        .get(local)
        .is_some_and(|id| sim.session().is_observer_house(id))
    {
        return None;
    }
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

/// Each owner's colour under the team-colours toggle, as `local_owner` sees
/// it. The relation view comes first and is unchanged: your own house blue,
/// your allies green. What changes is the enemy side, where every launch team
/// takes its own colour from the rules' palette
/// ([`crate::rules::team_colors`]) instead of the single hostile red, so a
/// large battle shows which team a dot on the radar belongs to.
///
/// Enemy teams take the palette in rank order — lowest team first, the local
/// team skipped — so the first enemy team is the red the relation view uses
/// and a one-enemy match looks exactly like Relation Colours. An enemy the
/// lobby left off every team then takes a colour no team holds, drawn from
/// its own name so it stays put; once the palette is spent it shares, as the
/// lobby's Random colour does. Passive houses keep their own colour, and an
/// observer (`None` local house) keeps the player colours.
pub(crate) fn team_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
    teams: Option<&HashMap<String, Option<u8>>>,
    palette: &crate::rules::team_colors::EnemyTeamPalette,
) -> Option<HouseColorMap> {
    if sim.session().is_observer_view() {
        return None;
    }
    let local = local_owner?;
    if sim
        .interner()
        .get(local)
        .is_some_and(|id| sim.session().is_observer_house(id))
    {
        return None;
    }
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    let team_of_owner = |owner: &str| teams.and_then(|teams| team_of(teams, owner));

    // Only the teams that will actually be painted rank: an enemy team's own
    // number decides where it sits, so the lowest hostile team takes the first
    // colour whatever its number is. The player's team and any team already on
    // the player's side are skipped rather than consuming a slot, or the red
    // would land on a house drawn blue.
    let ranks = crate::rules::team_colors::enemy_team_ranks(
        house_colors.keys().filter_map(|owner| {
            (!passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str()))
            .then(|| team_of_owner(owner))
            .flatten()
        }),
        None,
    );

    // Teamless enemies pick from what the teams did not take, in name order so
    // the shrinking free list is handed out the same way on every frame.
    let mut taken: Vec<HouseColorIndex> = ranks
        .values()
        .filter_map(|rank| palette.team_color(*rank))
        .collect();
    let mut teamless: Vec<&String> = house_colors
        .keys()
        .filter(|owner| {
            !passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str())
                && team_of_owner(owner).is_none()
        })
        .collect();
    teamless.sort();
    let mut teamless_colors: HashMap<&str, HouseColorIndex> = HashMap::new();
    for owner in teamless {
        if let Some(color) = palette.teamless_color(owner, &taken) {
            taken.push(color);
            teamless_colors.insert(owner.as_str(), color);
        }
    }
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else if let Some(entry) = team_of_owner(owner)
                    .and_then(|team| ranks.get(&team))
                    .and_then(|rank| palette.team_color(*rank))
                {
                    entry
                } else if let Some(&entry) = teamless_colors.get(owner.as_str()) {
                    entry
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

/// The launch team a house plays on, from the match's cached map.
fn team_of(teams: &HashMap<String, Option<u8>>, owner: &str) -> Option<u8> {
    teams.get(&owner.to_ascii_uppercase()).copied().flatten()
}

/// Whether `owner` is a passive house (civilians, tech buildings) or the
/// literal Neutral, which keeps its own colour under every recolour toggle.
fn passive_house(sim: &crate::sim::world::Simulation, owner: &str) -> bool {
    sim.interner().get(owner).is_none_or(|id| {
        sim.houses()
            .get(&id)
            .is_some_and(|house| house.multiplay_passive())
    }) || owner.eq_ignore_ascii_case("Neutral")
}

#[cfg(all(test, tests_app_presentation))]
mod relation_colour_tests {
    use super::*;
    use crate::rules::house_colors::HouseColorIndex;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    /// Passive houses keep their own colour, and an observer, with no house
    /// of its own, sees every player colour unchanged.
    #[test]
    fn relation_colours_spare_passive_houses_and_observers() {
        let mut sim = Simulation::with_seed(1);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Friend", "Foe", "Civ", "Obs"]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["FRIEND".into()].into());
        let observer = sim.interner().get("Obs").unwrap();
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![observer]);

        let seen = relation_house_colors(&sim, &colors, Some("Player")).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Friend"], RELATION_ALLY);
        assert_eq!(seen["Foe"], RELATION_ENEMY);
        assert_eq!(seen["Civ"], colors["Civ"]);
        assert_eq!(relation_house_colors(&sim, &colors, Some("Obs")), None);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(observer));
        let local = sim
            .session()
            .current_house()
            .map(|house| sim.interner().resolve(house));
        assert_eq!(local, Some("Obs"));
        assert_eq!(relation_house_colors(&sim, &colors, local), None);
        assert_eq!(relation_house_colors(&sim, &colors, None), None);
    }

    /// Team colours keep the relation view's own side and allies, give each
    /// enemy team the palette in rank order, and hand a teamless enemy a
    /// colour no team holds before it shares.
    #[test]
    fn team_colours_keep_self_blue_and_split_enemies_by_team() {
        let mut sim = Simulation::with_seed(2);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Mate", "Rival", "Other", "Stray", "Civ"]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["MATE".into()].into());

        let mut teams: HashMap<String, Option<u8>> = HashMap::new();
        teams.insert("PLAYER".into(), Some(0));
        teams.insert("MATE".into(), Some(0));
        teams.insert("RIVAL".into(), Some(1));
        teams.insert("OTHER".into(), Some(2));
        teams.insert("STRAY".into(), None);
        teams.insert("CIV".into(), Some(1));

        // Three warm colours from the rules' palette, as `[Colors]` entries.
        let palette = crate::rules::team_colors::EnemyTeamPalette::with_entries(&[
            HouseColorIndex(5),
            HouseColorIndex(7),
            HouseColorIndex(9),
        ]);
        let seen =
            team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF, "your own house stays blue");
        assert_eq!(seen["Mate"], RELATION_ALLY, "allies stay green");
        assert_eq!(
            seen["Rival"],
            palette.entries()[0],
            "first enemy team is red"
        );
        assert_eq!(
            seen["Other"],
            palette.entries()[1],
            "the second enemy team takes the next colour"
        );
        assert_eq!(
            seen["Stray"],
            palette.entries()[2],
            "a teamless enemy takes the colour no team holds"
        );
        // A passive house keeps its own colour even when its map team says
        // otherwise.
        assert_eq!(seen["Civ"], colors["Civ"]);

        // No local house or a seated observer house: observers keep player colours.
        assert_eq!(
            team_house_colors(&sim, &colors, None, Some(&teams), &palette),
            None
        );
        let obs = sim.intern("Obs");
        sim.register_house(HouseState::new(obs, 6, None, true, 0, 10));
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![obs]);
        assert_eq!(
            team_house_colors(&sim, &colors, Some("Obs"), Some(&teams), &palette),
            None
        );

        // A player with no team still sees the teams around them, ranked from
        // the lowest team.
        let mut teamless_player = teams.clone();
        teamless_player.insert("PLAYER".into(), None);
        let seen = team_house_colors(
            &sim,
            &colors,
            Some("Player"),
            Some(&teamless_player),
            &palette,
        )
        .unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Rival"], palette.entries()[0]);

        // No teams at all: every enemy is teamless and takes a palette colour,
        // never the self blue or the ally green.
        let seen = team_house_colors(&sim, &colors, Some("Player"), None, &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Mate"], RELATION_ALLY);
        for enemy in ["Rival", "Other", "Stray"] {
            assert!(
                palette.entries().contains(&seen[enemy]),
                "{enemy} takes a warm palette colour"
            );
        }

        // No warm colour in the rules: the view falls back to the relation
        // red rather than inventing one.
        let empty = crate::rules::team_colors::EnemyTeamPalette::default();
        let seen = team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &empty).unwrap();
        assert_eq!(seen["Rival"], RELATION_ENEMY);
        assert_eq!(seen["Player"], RELATION_SELF);
    }
}

/// The cameo status strip's labels: `TXT_READY`, gamemd's strip draw's
/// `TXT_HOLD` ("On Hold") for suspended production, and
/// `SuperClass::NameReadiness6CC2B0`'s drain labels `TXT_CHARGING` and
/// `TXT_FIRESTORM_ON`. Resolved with the incoming world and after the string
/// table's labels change (`loading::transitions::resolve_status_texts`),
/// not with every sidebar draw.
#[derive(Debug, Clone)]
pub struct StatusTexts {
    pub ready: String,
    pub hold: String,
    pub charging: String,
    pub active: String,
}

impl StatusTexts {
    pub fn resolve(strings: &Strings) -> Self {
        Self {
            ready: strings.label("TXT_READY", "Ready"),
            hold: strings.label("TXT_HOLD", "On Hold"),
            charging: strings.label("TXT_CHARGING", "Charging"),
            active: strings.label("TXT_FIRESTORM_ON", "Firestorm On"),
        }
    }
}

/// The labels while no string table is loaded.
impl Default for StatusTexts {
    fn default() -> Self {
        Self {
            ready: "Ready".to_owned(),
            hold: "On Hold".to_owned(),
            charging: "Charging".to_owned(),
            active: "Firestorm On".to_owned(),
        }
    }
}

/// Normalized `[x, y, w, h]` window-fraction rects reported by a touch HUD
/// overlay so `super_timers` can stay clear of its drawer, dock, and safe area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TouchHudRects {
    drawer: Option<[f32; 4]>,
    dock: Option<[f32; 4]>,
    safe: Option<[f32; 4]>,
}

impl TouchHudRects {
    pub(crate) fn drawer(&self) -> Option<[f32; 4]> {
        self.drawer
    }

    pub(crate) fn dock(&self) -> Option<[f32; 4]> {
        self.dock
    }

    pub(crate) fn safe(&self) -> Option<[f32; 4]> {
        self.safe
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn is_empty(&self) -> bool {
        self.drawer.is_none() && self.dock.is_none() && self.safe.is_none()
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn normalize_rect(x: f32, y: f32, w: f32, h: f32) -> Option<[f32; 4]> {
        if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
            || w <= 0.0
            || h <= 0.0
        {
            return None;
        }
        let left = x.clamp(0.0, 1.0);
        let top = y.clamp(0.0, 1.0);
        let right = (x + w).clamp(0.0, 1.0);
        let bottom = (y + h).clamp(0.0, 1.0);
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_drawer(&mut self, open: bool, x: f32, y: f32, w: f32, h: f32) {
        if !open {
            self.drawer = None;
        } else if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.drawer = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_dock(&mut self, open: bool, x: f32, y: f32, w: f32, h: f32) {
        if !open {
            self.dock = None;
        } else if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.dock = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn set_safe(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if let Some(rect) = Self::normalize_rect(x, y, w, h) {
            self.safe = Some(rect);
        }
    }

    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(all(test, tests_app_presentation))]
mod replaced_world_tests {
    use super::*;
    use crate::map::lighting::{CellLightGrid, LightingConfig};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayTypeRegistry;
    use crate::sim::world::Simulation;

    /// A world with a crate overlay on each of `cells`.
    fn world(cells: &[(u16, u16)]) -> Simulation {
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=CRATE\n[CRATE]\nCrate=yes\n"),
            None,
        );
        let id = registry.id_for_name("CRATE").unwrap();
        let mut sim = Simulation::with_seed(0);
        sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_grid(
            20,
            20,
            crate::map::resolved_terrain::test_flat_cell,
        ));
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(20, 20);
        for &(x, y) in cells {
            grid.place_overlay(x, y, id, u8::MAX);
        }
        *sim.overlay_grid_mut_for_test() = Some(grid);
        sim
    }

    fn presentation(sim: &Simulation) -> MatchPresentationState {
        let mut presentation = MatchPresentationState::new(MatchPresentationInit {
            high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
            sidebar_layout_spec: Default::default(),
            tooltips: Default::default(),
            in_game_options: Default::default(),
            target_lines: Default::default(),
            digital_display_enabled: false,
            show_placement_preview: false,
            #[cfg(feature = "phobos")]
            show_flash_on_selecting: false,
            show_power_plant_enhancer_range: false,
            show_weeds_counter: false,
            type_select_use_ifv_mode: false,
            hide_laser_trail_effects: false,
            priority_deploy_filtering: false,
            superweapon_sidebar_required_significance: 0,
            software_cursor: None,
            ra2_shell_cursor: None,
        });
        let terrain = sim.resolved_terrain().unwrap();
        presentation.effects_mut().lighting_mut().install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((terrain, sim)),
            None,
        );
        let overlays = sim.overlay_grid().unwrap().occupied_entries();
        presentation
            .map_view_mut()
            .overlays_mut()
            .replace_from_source(overlays);
        presentation
    }

    /// The overlay cells and the light of a cell `presentation` draws.
    fn drawn(presentation: &MatchPresentationState) -> (Vec<(u16, u16)>, String) {
        let overlays = presentation.map_view().overlays().as_slice();
        let grid = presentation.effects().lighting().grid();
        let light = grid.cell_light_at((10, 10)).unwrap();
        let light = format!("{light:?} {:?}", grid.palette_rgb(light.profile_id));
        (overlays.iter().map(|e| (e.rx, e.ry)).collect(), light)
    }

    /// A replay jump goes either way past a wall, a crate or a radiation field.
    #[test]
    fn a_jump_draws_the_overlays_and_the_light_of_its_own_frame() {
        let early = world(&[(1, 1), (2, 2)]);
        let mut late = world(&[(2, 2), (3, 3)]);
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\n\
             RadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n",
        ))
        .unwrap();
        let mut sources = std::mem::take(late.lighting_sources_mut_for_test());
        late.radiation_mut_for_test().apply_detonation(
            crate::sim::radiation::RadDetonation {
                rx: 10,
                ry: 10,
                rad_level: 500,
                spread: 2,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            0,
            "TEMPERATE",
            &rules,
            None,
            &mut sources,
        );
        *late.lighting_sources_mut_for_test() = sources;

        let (at_early, at_late) = (drawn(&presentation(&early)), drawn(&presentation(&late)));
        assert_ne!(at_early.1, at_late.1, "the field lights its cell");
        let mut jumping = presentation(&early);
        jumping.draw_replaced_world(&late);
        assert_eq!(drawn(&jumping), at_late);
        jumping.draw_replaced_world(&early);
        assert_eq!(drawn(&jumping), at_early);
    }
}
