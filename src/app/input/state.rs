//! Match input owner (F12 `MatchInputState`): camera, zoom, cursor, held
//! keys, hotkey bindings, and the TypeSelect input machine.
//!
//! These are the app-side input/viewport facts for the running match (and the
//! shells that reuse the same cursor/key plumbing). Sim-authoritative input —
//! queued commands — lives in the simulation, never here.

use super::context_order::bridge_picker::BridgePicker;
use crate::app::types::BuildingPlacementTarget;
use crate::sim::intern::InternedId;
use crate::sim::production::BuildingPlacementPreview;
use crate::sim::snapshot::saved_local_view::{
    SavedCursorModes, SavedLocalView, SavedLocalViewError, SavedTargeting,
};
use crate::ui::main_menu_dialogs::options::ZoomGeometry;
use std::collections::HashSet;
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, ModifiersState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TacticalPointerMode<'a> {
    Ordinary,
    SuperWeapon(&'a str),
    RepairSell,
    /// Display `+0x11B2` ([`crate::app::input::power_mode`]).
    Power,
}

/// Read-only current and deferred placement references at an input boundary.
/// Diagnostics borrow the existing owner; they keep no second transaction.
pub struct BuildingPlacementInputView<'a> {
    pub current: Option<&'a BuildingPlacementTarget>,
    pub saved_retry: Option<&'a BuildingPlacementTarget>,
    pub current_preview_present: bool,
    pub saved_preview_present: bool,
}

/// BandBoxLeftUp4ABBF5 saves current placement independently of its active
/// cursor. A later HousePlace4FB35F failure restores this transaction, rather
/// than inferring the target from the failing event's type.
struct SavedBuildingPlacement {
    target: BuildingPlacementTarget,
    category: Option<crate::sim::production::ProductionCategory>,
    retry_preview: Option<BuildingPlacementPreview>,
    pending_preview: Option<BuildingPlacementPreview>,
}

/// A saved view whose identities and selection timeline were checked against
/// the prepared world. Commit performs no further admission or command work.
#[derive(Debug)]
pub struct PreparedSavedLocalView {
    saved: SavedLocalView,
    targeting: Option<crate::app::types::TargetingMode>,
}

impl PreparedSavedLocalView {
    /// Validate before replacing either the world or its input owner. Stable
    /// IDs are resolved only against the incoming world, never the outgoing one.
    pub fn new(
        saved: SavedLocalView,
        simulation: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<Self, SavedLocalViewError> {
        saved.validate_structure()?;
        let follow_target = saved.follow_target();
        for (field, references) in [
            ("selection", saved.selection_order()),
            ("Follow", follow_target.as_slice()),
        ] {
            for &object_id in references {
                if simulation.entities().get(object_id).is_none() {
                    return Err(SavedLocalViewError::MissingEntityReference { field, object_id });
                }
            }
        }
        let (order, pending) = crate::app::input::dispatch::selection_order_for_world(
            simulation,
            Some(rules),
            saved.selection_order(),
            saved.selection_order_pending(),
            &[],
        );
        if order != saved.selection_order() || pending != saved.selection_order_pending() {
            return Err(SavedLocalViewError::SelectionTimelineMismatch);
        }
        let unknown = |field, name: &str| SavedLocalViewError::UnknownName {
            field,
            name: name.to_owned(),
        };
        let targeting = match &saved.modes().targeting {
            None => None,
            Some(SavedTargeting::SuperWeapon(name)) => {
                rules
                    .super_weapon(name)
                    .ok_or_else(|| unknown("superweapon", name))?;
                Some(crate::app::types::TargetingMode::SuperWeapon(name.clone()))
            }
            Some(SavedTargeting::BuildingPlacement {
                type_id,
                product_id,
                owner,
            }) => {
                rules
                    .object(type_id)
                    .ok_or_else(|| unknown("placement type", type_id))?;
                if let Some(object_id) = *product_id
                    && simulation.entities().get(object_id).is_none()
                {
                    return Err(SavedLocalViewError::MissingEntityReference {
                        field: "placement",
                        object_id,
                    });
                }
                let owner = simulation
                    .interner()
                    .get(owner)
                    .ok_or_else(|| unknown("placement House", owner))?;
                Some(crate::app::types::TargetingMode::BuildingPlacement(
                    BuildingPlacementTarget::new(type_id.clone(), *product_id, owner),
                ))
            }
        };
        Ok(Self { saved, targeting })
    }

    /// Restore persistent owners after navigation's world-replacement
    /// invalidation. Active YR PlanMgr is reset, not restored. The Tactical view has its own owner,
    /// camera::restore_tactical_view, applied once new geometry is installed.
    pub fn commit_into(
        self,
        input: &mut MatchInputState,
        sidebar: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) {
        input.reset_transient_world_state();
        input
            .view_bookmarks
            .restore_saved_cells(self.saved.view_bookmarks());
        let modes = self.saved.modes();
        sidebar.restore_saved_cursor_modes(modes.repair, modes.sell);
        sidebar.command_bar_closed = modes.command_bar_closed;
        input.targeting_mode = self.targeting;
        input.foundation_latch = FoundationLatch::from_saved(modes.foundation);
        let (order, pending, follow) = self.saved.into_local_input();
        input.replace_selection_order(order, pending);
        input.follow_target = follow;
    }
}

#[path = "band_box.rs"]
mod band_box;
pub use band_box::{BandBoxState, SelectAction};

/// Only a reconciliation can certify an order for a specific world.
/// A pending click takes priority over membership from the last tick.
#[derive(PartialEq, Eq)]
enum SelectionStatus {
    Unchecked,
    /// An empty list makes no prediction. Saves restore the authoritative
    /// command and group, so the prediction is never needed for correctness.
    Pending(Vec<u64>),
    Current {
        revision: u64,
        rules: Option<u64>,
    },
}

/// One battlefield click requested by the selection drawer. This belongs to
/// the selection, independently of held modifiers and the attack-move toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitTarget {
    ForceFire,
    Advance,
}

/// A panel click can name more aircraft than fit in one mod message.
/// Keep the original recipients until the command stream accepts the click.
#[derive(Default)]
pub struct FlightOrders {
    owner: String,
    pending: std::collections::VecDeque<(u32, u8)>,
    last_issue: Option<u32>,
}

impl FlightOrders {
    pub fn enqueue(&mut self, owner: &str, jets: &[u64], order: u8) {
        if self.owner != owner {
            self.pending.clear();
            self.owner = owner.to_owned();
        }
        // A later choice replaces pending choices for the same aircraft.
        // Recall and loadout are independent.
        let selected: HashSet<_> = jets.iter().copied().collect();
        self.pending.retain(|&(id, prior)| {
            (prior == 3) != (order == 3) || !selected.contains(&u64::from(id))
        });
        self.pending.extend(
            jets.iter()
                .filter_map(|&id| u32::try_from(id).ok().map(|id| (id, order))),
        );
    }

    pub fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn issue(&mut self, owner: &str, frame: u32, submit: impl FnOnce(Vec<u8>) -> bool) {
        if self.owner != owner {
            self.pending.clear();
            return;
        }
        let Some(&(_, order)) = self.pending.front() else {
            return;
        };
        // One per transfer leaves room for another mod action and stays under
        // the rolling limit of 16 messages per 15 simulation frames.
        if self.last_issue == Some(frame) {
            return;
        }
        let mut data = vec![b'F', order];
        let mut count = 0;
        for &(id, next) in self.pending.iter().take(23) {
            if next != order {
                break;
            }
            data.extend(id.to_le_bytes());
            count += 1;
        }
        if submit(data) {
            self.pending.drain(..count);
            self.last_issue = Some(frame);
        }
    }
}

pub struct MatchInputState {
    /// Presentation display depth; ScenarioSession owns the gameplay lock.
    cursor_visibility: crate::app::input::cursor::CursorVisibility,
    /// The cursor the last drawn frame showed. Native's SetCursor writes are
    /// retained state, and over the sidebar only a LEFTUP dispatch writes one.
    shown_cursor: Option<crate::app::types::CursorFeedbackKind>,
    /// The drawn software cursor's phase (`MouseClass` `CurrentCursor` /
    /// `CursorFrame`). The phase steps where the frame is chosen, inside the
    /// shell and match draws (`shell_pass`,
    /// `ui_overlays::build_software_cursor_instances`), which take the match
    /// state for writing. Stepping it before the draw would choose the frame
    /// apart from the targets and planning-node test that pick the sequence.
    software_cursor_animation: crate::app::input::cursor::CursorAnimation,
    /// The cursor's targets and feedback as last read with the world home
    /// (`sim_host::home_answer`): both walk the live objects, which a draw
    /// beside a lent tick may not read. Cells: the asking draws hold the app
    /// state through `&`.
    cursor_targets_seen: std::cell::RefCell<crate::app::input::cursor::CursorTargets>,
    cursor_feedback_seen: std::cell::RefCell<Option<crate::app::types::CursorFeedbackKind>>,
    camera_x: f32,
    camera_y: f32,
    /// Camera-owned requests awaiting Tactical__AI's next single commit.
    pending_camera_scroll: crate::app::input::camera::PendingCameraScroll,
    /// Local camera only. A saved view restores its distance at rest.
    zoom: crate::app::input::camera::ZoomMotion,
    /// Lower zoom floor for a whole-map video.
    #[cfg(feature = "video")]
    zoom_floor_override: Option<f32>,
    /// World-space anchor point for zoom animation. The camera adjusts each frame
    /// so this world point stays at `zoom_anchor_screen` during the zoom ease.
    zoom_anchor_world: [f32; 2],
    /// Screen-space position of the zoom anchor (cursor position when wheel fired).
    zoom_anchor_screen: [f32; 2],
    /// Mouse edge auto-scroll ramp state (gamemd's CoastLevel and its 16 ms timer).
    edge_scroll: crate::app::input::camera::EdgeScrollState,
    /// Tactical mouse capture and right-drag pan anchor.
    tactical_mouse: crate::app::input::camera::TacticalMouseState,
    /// The four camera bookmarks (View1..4 / SetView1..4).
    view_bookmarks: crate::app::input::camera::ViewBookmarks,
    cursor_x: f32,
    cursor_y: f32,
    /// The match zoom `cursor_x`/`cursor_y` are in; `None` is window pixels.
    /// [`MatchInputState::sync_cursor_space`] keeps it matching the current screen.
    cursor_zoom: Option<crate::ui::main_menu_dialogs::options::ZoomGeometry>,
    /// Last physical window event, used only to measure confined cursor motion.
    /// The source cursor above remains authoritative; this anchor is neither
    /// saved nor simulation state and is discarded when pointer focus changes.
    last_cursor_window: Option<(f32, f32)>,
    keys_held: HashSet<KeyCode>,
    /// Whether the last window event found the match paused, and the keys
    /// released since then: a pause admits no held-key change, so its end
    /// applies them ([`Self::track_pause`]).
    paused_at_last_event: bool,
    released_while_paused: HashSet<KeyCode>,
    camera_scroll_keys: super::hotkeys::CameraScrollKeys,
    hotkey_bindings: crate::app::input::hotkeys::HotkeyBindings,
    // Match-local availability, separate from saved bindings and keyboard resets.
    controller_keys: bool,
    hotkey_modifiers: ModifiersState,
    /// Local AllToCheer730F30 admission scalar84555C. The simulation owns
    /// queued events; this frame only throttles their local input producer.
    last_cheer_frame: i32,
    /// Hybrid held/tap state for the retail TypeSelect command.
    type_select: crate::app::types::TypeSelectInputState,
    /// VERA formation line: its held key and the line being drawn.
    formation_line: super::formation_line::FormationLineState,
    move_together_key: Option<KeyCode>,
    move_together_serial: u32,
    /// VERA formation lock: which units keep their places in a move.
    formation_locks: super::formation_lock::FormationLocks,
    /// Local Alt+wheel gesture. Only the resulting MoveToDeck enters the simulation.
    bridge_picker: Option<BridgePicker>,
    planning: crate::app::input::planning_mode::PlanningInputState,
    /// VERA ferry order: the armed drop click and the local routes.
    ferry: super::ferry::FerryState,
    /// VERA guard zone order: the armed area click and active ground/air guards.
    guard_zone: super::guard_zone::GuardZoneState,
    /// VERA Auto Repair: the Repair orders sent and not yet seen to land.
    auto_repair: super::auto_repair::AutoRepairState,
    /// VERA primary rotation: the factory groups that take turns.
    primary_rotation: super::primary_rotation::PrimaryRotationState,
    category_navigation:
        crate::app::input::dispatch::selection_navigation::CategoryNavigation,
    /// Original CursorCheat toggle A8F7D8, consumed by tactical tooltips.
    cursor_coordinates: bool,
    /// One-shot Shift+S request, consumed at the next render submission.
    retail_screenshot_requested: bool,
    /// Button owning the pending radar press. VERA right-click controls use
    /// Right; retail input uses Left. Other button edges cannot steal it.
    minimap_press_button: Option<MouseButton>,
    /// The touch HUD's minimap press moved; its release finishes a pan, not an order.
    minimap_drag: bool,
    /// Touch gestures translated into mouse input (Windows touchscreens). Its
    /// sticky gesture lives here, beside the other pointer bytes, so the match
    /// teardown ladder resets it with them.
    touch_mapper: crate::app::input::touch::TouchMouseMapper,
    /// The browser touch HUD's force-fire button: the next order is given as
    /// with Ctrl held (`dispatch::is_ctrl_held`). Never set elsewhere.
    touch_force_fire: bool,
    unit_target: Option<UnitTarget>,
    /// The command bar's attack-move toggle (VERA): while on, every order
    /// that would move attack-moves, as if the attack-move chord were held;
    /// the chord itself still works.
    attack_move_mode: bool,
    /// The cursor position came from a touch, not a hardware pointer. VERA
    /// internal: edge auto-scroll needs a pointer that can leave the band, and
    /// a lifted finger leaves the synthetic cursor parked. The next real
    /// `CursorMoved` clears it.
    cursor_from_touch: bool,
    /// Selection drag state — tracks mouse drag for box-select.
    selection_state: BandBoxState,
    /// Player-side `g_CurrentObjects` order. Selection commands update this
    /// immediately; the post-sim reconciliation removes lifecycle departures.
    selection_order: Vec<u64>,
    selection_status: SelectionStatus,
    /// Existing selection paths speak by default; held TypeSelect batches
    /// temporarily suppress and restore this latch.
    selection_voice_enabled: bool,
    /// Pending order mode for the next right-click command.
    queued_order_mode: crate::app::types::OrderMode,
    /// Slot and wall-clock instant of the last plain control-group recall, for
    /// the 800 ms double-tap that centres the camera. Wall clock, never sim
    /// state: the original stamps `timeGetTime()` here and only a recall writes
    /// it — assigning with Ctrl+digit never does.
    last_control_group_press: Option<(usize, crate::util::time::Instant)>,
    /// VERA right-click orders: the last ordinary tactical selection click,
    /// for the modern-RTS double-click select-same-type-on-screen shortcut.
    /// Wall clock, never sim state; the host's double-click time and rectangle
    /// decide the pair. Only an admitted selection click writes it.
    last_selection_click: Option<(vera20k_gui::UiMs, i32, i32)>,
    /// Types the local player builds endlessly (Ctrl + left click on a cameo).
    build_repeat: crate::app::input::build_repeat::BuildRepeat,
    flight_orders: FlightOrders,
    /// The object the camera is following, i.e. `DisplayClass +0x11A0` behind
    /// its valid byte `+0x119C`. `None` is the cleared pair.
    follow_target: Option<u64>,
    /// Mutually-exclusive cursor-on-tactical-map targeting mode (building
    /// placement OR superweapon). Right-click clears; Options preserves it. Arming one
    /// kind clears the other.
    targeting_mode: Option<crate::app::types::TargetingMode>,
    /// Closed owner for the provider building id armed from the experimental
    /// Left Support Powers bar (`SuperWeaponPerBuilding=yes`) so firing launches
    /// and recharges that exact silo.
    armed_super_weapon_building: ArmedSuperWeaponBuilding,
    /// An unconfirmed offline chat order temporarily owns the mouse without
    /// disturbing selected units or a ready sidebar product.
    skirmish_spawn: Option<super::chat::SpawnOrder>,
    /// Current placement preview for the armed building, if any.
    building_placement_preview: Option<crate::sim::production::BuildingPlacementPreview>,
    foundation_latch: FoundationLatch,
    saved_building_placement: Option<SavedBuildingPlacement>,
    /// How many placements a click handed to the simulation, and the last
    /// one's type: what a client module's `PlacementEnded` reports
    /// (`ui_modules`), however many render frames it missed.
    building_placement_submits: (u32, Option<String>),
}

/// Owner for the specific provider building id selected when arming a
/// multi-silo (`SuperWeaponPerBuilding=yes`) superweapon from the experimental
/// Left Support Powers bar.
#[derive(Debug, Default)]
pub struct ArmedSuperWeaponBuilding {
    armed: Option<(String, u64)>,
}

impl ArmedSuperWeaponBuilding {
    pub fn arm(&mut self, section: &str, building_id: Option<u64>) {
        self.armed = building_id.map(|bid| (section.to_owned(), bid));
    }

    pub fn take_for(&mut self, section: &str) -> Option<u64> {
        self.armed
            .take()
            .and_then(|(armed_sw, bid)| armed_sw.eq_ignore_ascii_case(section).then_some(bid))
    }

    pub fn clear(&mut self) {
        self.armed = None;
    }

    pub fn clear_if(&mut self, building_id: u64) {
        if self.armed.as_ref().is_some_and(|(_, bid)| *bid == building_id) {
            self.armed = None;
        }
    }
}

/// `DisplayClass +0x1174`, kept here as the foundation's top-left Cell, and `+0x1181`,
/// whether the whole foundation was visible there, which `BandBox_LeftUp`
/// tests (`0x004ABAB2`). `UpdateFoundationCenter @ 0x004A91B0` keeps both
/// across placements and writes the visibility only when the Cell moves
/// (early exit `0x004A9356..0x004A936E`, write `0x004A94DA`). `None` is the
/// constructor's null Cell (`0x004A873D`, `0x004A875F`).
///
/// RESIDUAL: native `+0x1174` holds the centre Cell and the top-left is it plus
/// the type's offset (`+0x1178`), so its compare differs from this top-left one
/// only on the first call after the armed type changes. Native also refreshes
/// proximity (`+0x1180`) only when the centre moves; the preview recomputes it,
/// and the grid colour with it, every frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FoundationLatch(Option<((u16, u16), bool)>);

impl FoundationLatch {
    /// The latched top-left Cell.
    pub fn origin(self) -> Option<(u16, u16)> {
        self.0.map(|(origin, _)| origin)
    }

    /// The latch as a save keeps it (`MouseClass::Load @ 0x005BDF70` reads
    /// the Display body back raw).
    pub fn saved(self) -> Option<((u16, u16), bool)> {
        self.0
    }

    pub fn from_saved(saved: Option<((u16, u16), bool)>) -> Self {
        Self(saved)
    }

    /// The call with no foundation armed stores the centre Cell alone
    /// (`0x004A92B5..0x004A92D8`).
    pub fn follow(&mut self, cell: (u16, u16)) {
        let visible = self.0.is_some_and(|(_, visible)| visible);
        self.0 = Some((cell, visible));
    }

    /// The armed foundation's call: `origin` is the top-left Cell it takes,
    /// `None` where it leaves the latched one, and `preview_at` builds the
    /// preview there. A moved foundation latches the preview's visibility; a
    /// still one hands the preview the latched value.
    pub fn place(
        &mut self,
        origin: Option<(u16, u16)>,
        preview_at: impl FnOnce((u16, u16)) -> Option<crate::sim::production::BuildingPlacementPreview>,
    ) -> Option<crate::sim::production::BuildingPlacementPreview> {
        let latched = self.0;
        let origin = origin.or(self.origin())?;
        let mut preview = preview_at(origin)?;
        match latched {
            Some((at, visible)) if at == origin => preview.foundation_visible = visible,
            _ => self.0 = Some((origin, preview.foundation_visible)),
        }
        Some(preview)
    }
}

impl MatchInputState {
    pub fn cursor_visibility(&self) -> &crate::app::input::cursor::CursorVisibility {
        &self.cursor_visibility
    }

    pub fn cursor_visibility_mut(&mut self) -> &mut crate::app::input::cursor::CursorVisibility {
        &mut self.cursor_visibility
    }

    pub fn pending_camera_scroll(&self) -> &crate::app::input::camera::PendingCameraScroll {
        &self.pending_camera_scroll
    }

    pub fn pending_camera_scroll_mut(
        &mut self,
    ) -> &mut crate::app::input::camera::PendingCameraScroll {
        &mut self.pending_camera_scroll
    }

    pub fn edge_scroll(&self) -> &crate::app::input::camera::EdgeScrollState {
        &self.edge_scroll
    }

    pub fn edge_scroll_mut(&mut self) -> &mut crate::app::input::camera::EdgeScrollState {
        &mut self.edge_scroll
    }

    pub fn tactical_mouse(&self) -> &crate::app::input::camera::TacticalMouseState {
        &self.tactical_mouse
    }

    pub fn tactical_mouse_mut(&mut self) -> &mut crate::app::input::camera::TacticalMouseState {
        &mut self.tactical_mouse
    }

    pub fn view_bookmarks(&self) -> &crate::app::input::camera::ViewBookmarks {
        &self.view_bookmarks
    }

    pub fn view_bookmarks_mut(&mut self) -> &mut crate::app::input::camera::ViewBookmarks {
        &mut self.view_bookmarks
    }

    pub fn camera_scroll_keys(&self) -> &super::hotkeys::CameraScrollKeys {
        &self.camera_scroll_keys
    }

    pub fn camera_scroll_keys_mut(&mut self) -> &mut super::hotkeys::CameraScrollKeys {
        &mut self.camera_scroll_keys
    }

    pub fn set_controller_keys(&mut self, available: bool) {
        self.controller_keys = available;
    }

    pub fn controller_keys(&self) -> bool {
        self.controller_keys
    }

    pub fn hotkey_bindings(&self) -> &crate::app::input::hotkeys::HotkeyBindings {
        &self.hotkey_bindings
    }

    pub fn hotkey_bindings_mut(&mut self) -> &mut crate::app::input::hotkeys::HotkeyBindings {
        &mut self.hotkey_bindings
    }

    pub fn type_select(&self) -> &crate::app::types::TypeSelectInputState {
        &self.type_select
    }

    pub fn type_select_mut(&mut self) -> &mut crate::app::types::TypeSelectInputState {
        &mut self.type_select
    }

    pub fn press_move_together(&mut self, key: KeyCode) {
        self.move_together_key = Some(key);
    }

    pub fn release_move_together(&mut self, key: KeyCode) {
        if self.move_together_key == Some(key) {
            self.move_together_key = None;
        }
    }

    /// Separate clicks from one sender even if they share a frame and a lead unit.
    /// The order carries this number to every peer.
    pub fn next_move_group(&mut self) -> u32 {
        self.move_together_serial = self.move_together_serial.wrapping_add(1);
        self.move_together_serial
    }

    pub fn move_together_held(&self) -> bool {
        self.move_together_key.is_some()
    }

    pub fn formation_line(&self) -> &super::formation_line::FormationLineState {
        &self.formation_line
    }

    pub fn formation_line_mut(&mut self) -> &mut super::formation_line::FormationLineState {
        &mut self.formation_line
    }

    pub fn formation_locks(&self) -> &super::formation_lock::FormationLocks {
        &self.formation_locks
    }

    pub fn formation_locks_mut(&mut self) -> &mut super::formation_lock::FormationLocks {
        &mut self.formation_locks
    }

    pub(super) fn bridge_picker(&self) -> Option<BridgePicker> {
        self.bridge_picker
    }

    pub(super) fn set_bridge_picker(&mut self, picker: Option<BridgePicker>) {
        self.bridge_picker = picker;
    }

    pub fn planning(&self) -> &crate::app::input::planning_mode::PlanningInputState {
        &self.planning
    }

    pub fn planning_mut(&mut self) -> &mut crate::app::input::planning_mode::PlanningInputState {
        &mut self.planning
    }

    pub fn ferry(&self) -> &super::ferry::FerryState {
        &self.ferry
    }

    pub fn ferry_mut(&mut self) -> &mut super::ferry::FerryState {
        &mut self.ferry
    }

    pub fn guard_zone(&self) -> &super::guard_zone::GuardZoneState {
        &self.guard_zone
    }

    pub fn guard_zone_mut(&mut self) -> &mut super::guard_zone::GuardZoneState {
        &mut self.guard_zone
    }

    pub fn auto_repair(&self) -> &super::auto_repair::AutoRepairState {
        &self.auto_repair
    }

    pub fn auto_repair_mut(&mut self) -> &mut super::auto_repair::AutoRepairState {
        &mut self.auto_repair
    }

    pub fn primary_rotation(&self) -> &super::primary_rotation::PrimaryRotationState {
        &self.primary_rotation
    }

    pub fn primary_rotation_mut(&mut self) -> &mut super::primary_rotation::PrimaryRotationState {
        &mut self.primary_rotation
    }

    pub fn category_navigation(
        &self,
    ) -> &crate::app::input::dispatch::selection_navigation::CategoryNavigation {
        &self.category_navigation
    }

    pub fn category_navigation_mut(
        &mut self,
    ) -> &mut crate::app::input::dispatch::selection_navigation::CategoryNavigation {
        &mut self.category_navigation
    }

    pub fn category_and_type_select_mut(
        &mut self,
    ) -> (
        &mut crate::app::input::dispatch::selection_navigation::CategoryNavigation,
        &crate::app::types::TypeSelectInputState,
    ) {
        (&mut self.category_navigation, &self.type_select)
    }

    pub fn touch_mapper(&self) -> &crate::app::input::touch::TouchMouseMapper {
        &self.touch_mapper
    }

    pub fn touch_mapper_mut(&mut self) -> &mut crate::app::input::touch::TouchMouseMapper {
        &mut self.touch_mapper
    }

    pub fn selection_state(&self) -> &BandBoxState {
        &self.selection_state
    }

    pub fn selection_state_mut(&mut self) -> &mut BandBoxState {
        &mut self.selection_state
    }

    pub fn planning_and_selection_mut(
        &mut self,
    ) -> (
        &mut crate::app::input::planning_mode::PlanningInputState,
        &mut BandBoxState,
    ) {
        (&mut self.planning, &mut self.selection_state)
    }

    pub fn build_repeat(&self) -> &crate::app::input::build_repeat::BuildRepeat {
        &self.build_repeat
    }

    pub fn build_repeat_mut(&mut self) -> &mut crate::app::input::build_repeat::BuildRepeat {
        &mut self.build_repeat
    }

    pub fn flight_orders_mut(&mut self) -> &mut FlightOrders {
        &mut self.flight_orders
    }

    pub fn armed_super_weapon_building(&self) -> &ArmedSuperWeaponBuilding {
        &self.armed_super_weapon_building
    }

    pub fn armed_super_weapon_building_mut(&mut self) -> &mut ArmedSuperWeaponBuilding {
        &mut self.armed_super_weapon_building
    }

    pub fn skirmish_spawn(&self) -> Option<&super::chat::SpawnOrder> {
        self.skirmish_spawn.as_ref()
    }

    pub fn skirmish_spawn_slot_mut(&mut self) -> &mut Option<super::chat::SpawnOrder> {
        &mut self.skirmish_spawn
    }

    pub fn foundation_latch(&self) -> &FoundationLatch {
        &self.foundation_latch
    }

    pub fn foundation_latch_mut(&mut self) -> &mut FoundationLatch {
        &mut self.foundation_latch
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_pending_building_placement_for_test(
        &mut self,
        target: BuildingPlacementTarget,
        category: Option<crate::sim::production::ProductionCategory>,
        pending_preview: Option<BuildingPlacementPreview>,
    ) {
        self.saved_building_placement = Some(SavedBuildingPlacement {
            target,
            category,
            retry_preview: None,
            pending_preview,
        });
    }
    /// DetermineAction692610 returns the selected object's action early.
    /// With no selection, its armed targeted Super overrides Repair/Sell
    /// and Power at692B06..692B24. Those three bytes are never on together
    /// (their setters clear each other), so their arms' order is moot.
    /// Cursor feedback and release share this decision; the existing Super
    /// producer still owns target admission and launch.
    /// Source: original gamemd.exe instructions.
    pub fn tactical_pointer_mode(
        &self,
        sidebar: &crate::ui::sidebar::gadget_flash::SidebarGadgetState,
        selection_empty: bool,
    ) -> TacticalPointerMode<'_> {
        if !selection_empty {
            return TacticalPointerMode::Ordinary;
        }
        if let Some(section) = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
        {
            return TacticalPointerMode::SuperWeapon(section);
        }
        if sidebar.repair_mode_on || sidebar.sell_mode_on {
            return TacticalPointerMode::RepairSell;
        }
        if sidebar.power_mode_on {
            return TacticalPointerMode::Power;
        }
        TacticalPointerMode::Ordinary
    }

    /// Display Cancel4AAD30 consumes one represented cursor rung: current
    /// placement product, Repair/Sell, Power (4AADD0), then Super. The mode
    /// setters still refuse a retained placement TYPE after its product
    /// expires. The caller handles the beacon rung (4AAE47) and the final
    /// UnselectAll rung. Waypoint remains an unrepresented Display flag.
    /// Source: original gamemd.exe4AAD34..4AAE84.
    pub fn cancel_pointer_mode(
        &mut self,
        sidebar: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) -> bool {
        if self.cancel_building_placement() {
            return true;
        }
        let placement_armed = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_some();
        if sidebar.repair_mode_on || sidebar.sell_mode_on {
            sidebar.disable_selection_modes(placement_armed);
            return true;
        }
        if sidebar.power_mode_on {
            sidebar.set_power_mode(false, placement_armed, 0);
            return true;
        }
        if self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
            .is_some()
        {
            self.targeting_mode = None;
            self.building_placement_preview = None;
            return true;
        }
        // A right click on the map or minimap cancels a one-shot panel
        // order before it can clear the selection or issue a terrain order.
        self.cancel_unit_target()
    }

    /// Record physical window input in the current screen's coordinate space.
    pub fn set_cursor_from_window(
        &mut self,
        point: (f32, f32),
        zoom: Option<ZoomGeometry>,
        confined: bool,
    ) {
        self.sync_cursor_space(zoom);
        (self.cursor_x, self.cursor_y) = match (zoom, self.last_cursor_window) {
            (Some(zoom), Some(previous)) if confined => {
                // The hidden OS pointer can enter the letterbox bars even
                // while confined to the client area. Clamp each movement so
                // reversing it immediately moves the visible cursor. Using
                // window events also works without a platform cursor warp.
                let current = zoom.source_to_window(self.cursor_x, self.cursor_y);
                zoom.window_to_source(
                    current.0 + (point.0 - previous.0),
                    current.1 + (point.1 - previous.1),
                )
            }
            (Some(zoom), _) => zoom.window_to_source(point.0, point.1),
            (None, _) => point,
        };
        self.last_cursor_window = Some(point);
        self.check_bridge_pointer();
    }

    /// Store a pointer position given in window pixels, in the space `screen`
    /// reads it in.
    pub fn set_cursor_from_window_in_screen(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &crate::ui::game_screen::GameScreen,
        x: f32,
        y: f32,
    ) {
        self.set_cursor_from_window(
            (x, y),
            renderer.tactical_zoom(screen),
            platform.confines_pointer(),
        );
    }

    /// Move the stored cursor into the space `screen` reads it in, before each
    /// window event.
    pub fn sync_cursor_space_in_screen(
        &mut self,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &crate::ui::game_screen::GameScreen,
    ) {
        self.sync_cursor_space(renderer.tactical_zoom(screen));
    }

    /// The pointer in the pixels the current screen paints and hit-tests in:
    /// the match frame's during a match (source pixels when zoomed), the
    /// window's elsewhere.
    pub fn cursor_position(&self) -> (f32, f32) {
        (self.cursor_x, self.cursor_y)
    }

    /// Composition pixels per source pixel in the cursor's current frame.
    pub(super) fn cursor_frame_scale(&self) -> f32 {
        self.cursor_zoom.map_or(1.0, ZoomGeometry::scale)
    }

    /// The pointer in window pixels, where the status cards paint even over
    /// a zoomed match; `zoom` is the match zoom in use.
    pub fn window_cursor_position(&self, zoom: Option<ZoomGeometry>) -> (f32, f32) {
        zoom.map_or((self.cursor_x, self.cursor_y), |zoom| {
            zoom.source_to_window(self.cursor_x, self.cursor_y)
        })
    }

    /// The building-placement section name while targeting places one.
    /// How many building placements a click handed to the simulation, and
    /// the last one's type.
    pub fn building_placement_submits(&self) -> (u32, Option<&str>) {
        let (count, kind) = &self.building_placement_submits;
        (*count, kind.as_deref())
    }

    pub fn armed_building_type(&self) -> Option<&str> {
        self.targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
    }

    /// The super weapon section name while targeting fires one.
    pub fn armed_super_weapon_type(&self) -> Option<&str> {
        self.targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_super_weapon)
    }

    /// The OS pointer's last position in window pixels, while one is known.
    pub fn pointer_in_window(&self) -> Option<(f32, f32)> {
        self.last_cursor_window
    }

    /// Begin a fresh physical pointer history after focus or client entry changes.
    pub fn reset_window_cursor_motion(&mut self) {
        self.bridge_picker = None;
        self.last_cursor_window = None;
    }

    /// Re-express a retained cursor after a resize or screen transition.
    pub fn sync_cursor_space(&mut self, zoom: Option<ZoomGeometry>) {
        if self.cursor_zoom != zoom {
            self.bridge_picker = None;
            // Tactical install already initializes source coordinates on entry.
            // Leaving or resizing a match maps through physical window pixels.
            if let Some(from) = self.cursor_zoom {
                let rendered = from.source_to_window(self.cursor_x, self.cursor_y);
                // Outside the match the OS cursor becomes visible again. Use
                // its actual position; capture-only source input has no such
                // anchor and keeps the existing rendered-position fallback.
                let point = if zoom.is_none() {
                    self.last_cursor_window.unwrap_or(rendered)
                } else {
                    rendered
                };
                (self.cursor_x, self.cursor_y) =
                    zoom.map_or(point, |to| to.window_to_source(point.0, point.1));
            } else {
                self.reset_window_cursor_motion();
            }
            self.cursor_zoom = zoom;
        }
    }

    /// Record one tactical selection click and answer whether it is the
    /// second click of a double-click. The modern-RTS
    /// select-same-type-on-screen shortcut is a VERA extension of
    /// `RightClickOrders`: a click it does not admit (the option off, or a
    /// click a held T, a modifier or an armed attack-move claims) discards the
    /// chain, so it never pairs with the next plain click.
    /// `point` is in physical window pixels, the space the host's double-click
    /// rectangle is measured in.
    pub fn note_tactical_selection_click(
        &mut self,
        admitted: bool,
        now: vera20k_gui::UiMs,
        point: (i32, i32),
    ) -> bool {
        if !admitted {
            self.last_selection_click = None;
            return false;
        }
        let (time, width, height) = crate::ui::shell::controller::host_double_click_limits();
        vera20k_gui::shell::list::is_double_click(
            &mut self.last_selection_click,
            now,
            point.0,
            point.1,
            (time.as_millis() as u64, width, height),
        )
    }

    /// Record the cursor a drawn frame shows (`None` is the normal arrow).
    pub fn note_shown_cursor(
        &mut self,
        kind: Option<crate::app::types::CursorFeedbackKind>,
    ) {
        self.shown_cursor = kind;
    }

    /// The index of the frame of `sequence` the software cursor draws for
    /// `id` right now, stepping its phase
    /// ([`crate::app::input::cursor::CursorAnimation::frame_index`]).
    pub fn software_cursor_frame_index(
        &mut self,
        id: crate::app::types::CursorId,
        sequence: &crate::app::types::SoftwareCursorSequence,
    ) -> Option<usize> {
        self.software_cursor_animation.frame_index(id, sequence)
    }

    /// Whether the drawn software cursor's next frame is due.
    pub fn software_cursor_step_due(&self) -> bool {
        self.software_cursor_animation.step_due()
    }

    /// DisplayCancel4AEAD0 resets the cursor shape through its animation
    /// owner (its `SetDefaultCursor(0, 0)`, `0x005BDA80`). The next ordinary
    /// draw starts the default shape at frame 0.
    pub fn reset_cursor_shape(&mut self) {
        self.software_cursor_animation = crate::app::input::cursor::CursorAnimation::new();
    }

    /// The cursor the last drawn frame showed, which stays where nothing
    /// writes one.
    pub fn shown_cursor(&self) -> Option<crate::app::types::CursorFeedbackKind> {
        self.shown_cursor
    }

    /// The cursor over the sidebar. SBGadget::Action 6ABA40 (flags 8,
    /// 6A4C12) and SelectClass::Action 6AAD00 (6AAD61) set the normal cursor,
    /// but their masks take LEFTUP and no LEFTHELD: with the left button held
    /// nothing writes one and the last cursor stays.
    pub fn sidebar_cursor(&self) -> Option<crate::app::types::CursorFeedbackKind> {
        if self.tactical_mouse.left_held() {
            self.shown_cursor
        } else {
            None
        }
    }

    /// The cursor while a tactical button holds the capture byte (`+0x555A`),
    /// or `None` without it. `ScrollClass::UpdateMouseScrolling` 0x00692F30
    /// then hands the frame to `BandBox_MouseMove` 0x004AC380 (left held) or
    /// `RightDragPan` 0x00693440 (right held) and returns
    /// (0x00692F85..0x00692FDB) before the action cursor
    /// (0x00692FFC..0x0069302F) and the edge-scroll block. The band sets the
    /// normal arrow as it activates (`SetCursor(0, 0)` at 0x004AC4DA); the pan
    /// writes only its own cursor, which the caller asks first. Otherwise
    /// nothing writes one and the last cursor stays.
    pub fn captured_cursor(&self) -> Option<Option<crate::app::types::CursorFeedbackKind>> {
        if !self.tactical_mouse.is_captured() {
            return None;
        }
        Some(if self.selection_state.is_band_box_active() {
            None
        } else {
            self.shown_cursor
        })
    }

    /// What the pointer was over when [`Self::answer_cursor_targets`] was last
    /// asked, for a picture that is drawn before it is asked again.
    pub fn last_hover(&self) -> Option<crate::app::input::entity_pick::HoverObject> {
        self.cursor_targets_seen.borrow().hover
    }

    pub fn answer_cursor_targets(
        &self,
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
        compute: impl FnOnce() -> crate::app::input::cursor::CursorTargets,
    ) -> crate::app::input::cursor::CursorTargets {
        crate::app::match_runtime::sim_host::home_answer(
            sim_runtime,
            &self.cursor_targets_seen,
            compute,
        )
    }

    pub fn answer_cursor_feedback(
        &self,
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
        compute: impl FnOnce() -> Option<crate::app::types::CursorFeedbackKind>,
    ) -> Option<crate::app::types::CursorFeedbackKind> {
        crate::app::match_runtime::sim_host::home_answer(
            sim_runtime,
            &self.cursor_feedback_seen,
            compute,
        )
    }

    pub fn cursor_coordinates_enabled(&self) -> bool {
        self.cursor_coordinates
    }

    pub fn toggle_cursor_coordinates(&mut self) {
        self.cursor_coordinates = !self.cursor_coordinates;
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn retail_screenshot_requested(&self) -> bool {
        self.retail_screenshot_requested
    }

    pub fn request_retail_screenshot(&mut self) {
        self.retail_screenshot_requested = true;
    }

    pub fn take_retail_screenshot_request(&mut self) -> bool {
        std::mem::take(&mut self.retail_screenshot_requested)
    }

    pub fn cursor_from_touch(&self) -> bool {
        self.cursor_from_touch
    }

    pub fn set_cursor_from_touch(&mut self, from_touch: bool) {
        self.cursor_from_touch = from_touch;
    }

    pub fn clear_selection_click_chain(&mut self) {
        self.last_selection_click = None;
    }

    pub fn last_control_group_press(&self) -> Option<(usize, crate::util::time::Instant)> {
        self.last_control_group_press
    }

    pub fn record_control_group_press(
        &mut self,
        press: Option<(usize, crate::util::time::Instant)>,
    ) {
        self.last_control_group_press = press;
    }

    pub fn selection_voice_enabled(&self) -> bool {
        self.selection_voice_enabled
    }

    pub fn set_selection_voice_enabled(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.selection_voice_enabled, enabled)
    }

    pub fn touch_force_fire(&self) -> bool {
        #[cfg(any(target_os = "android", test))]
        if self.cursor_from_touch() && self.touch_mapper.classic.aiming() {
            return true;
        }
        self.touch_force_fire
    }

    pub fn arm_unit_target(&mut self, target: UnitTarget) {
        self.reset_order_latches();
        self.unit_target = Some(target);
    }

    pub fn cancel_unit_target(&mut self) -> bool {
        self.unit_target.take().is_some()
    }

    pub fn force_fire_armed(&self) -> bool {
        self.unit_target == Some(UnitTarget::ForceFire) || self.touch_force_fire()
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub fn set_touch_force_fire(&mut self, armed: bool) {
        if armed {
            self.cancel_unit_target();
        }
        self.touch_force_fire = armed;
    }

    pub fn queued_order_mode(&self) -> crate::app::types::OrderMode {
        if self.unit_target == Some(UnitTarget::ForceFire) {
            return crate::app::types::OrderMode::Move;
        }
        if self.attack_move_mode || self.unit_target == Some(UnitTarget::Advance) {
            return crate::app::types::OrderMode::AttackMove;
        }
        self.queued_order_mode
    }

    /// Whether the attack-move chord is armed for
    /// the next click, apart from the mode.
    pub fn attack_move_chord(&self) -> bool {
        self.unit_target == Some(UnitTarget::Advance)
            || self.queued_order_mode == crate::app::types::OrderMode::AttackMove
    }

    /// The attack-move mode of the command bar's
    /// toggle.
    pub fn attack_move_mode(&self) -> bool {
        self.attack_move_mode
    }

    pub fn toggle_attack_move_mode(&mut self) {
        self.bridge_picker = None;
        self.cancel_unit_target();
        self.attack_move_mode = !self.attack_move_mode;
    }

    pub fn set_queued_order_mode(&mut self, mode: crate::app::types::OrderMode) {
        self.bridge_picker = None;
        self.cancel_unit_target();
        self.queued_order_mode = mode;
    }

    /// Clear transient order latches (drawer, keyboard and touch)
    /// at the end of a battlefield click or order dispatch.
    pub fn reset_order_latches(&mut self) {
        self.bridge_picker = None;
        self.cancel_unit_target();
        self.queued_order_mode = crate::app::types::OrderMode::Move;
        self.touch_force_fire = false;
    }

    /// Touch Force Fire acts like Ctrl on the battlefield only. It must
    /// never turn a normal or batch production tap into a repeat toggle.
    pub fn endless_build_requested(&self, explicit: bool) -> bool {
        explicit || self.hotkey_modifiers.control_key()
    }

    pub fn hotkey_modifiers(&self) -> ModifiersState {
        self.hotkey_modifiers
    }

    pub fn clear_hotkey_modifiers(&mut self) {
        self.bridge_picker = None;
        self.hotkey_modifiers = ModifiersState::empty();
    }

    pub fn record_modifier_key(
        &mut self,
        tracker: &mut crate::app::state::platform::KeyboardModifiers,
        code: KeyCode,
        logical: Option<&winit::keyboard::Key>,
        pressed: bool,
        paused: bool,
    ) {
        tracker.record_key(&mut self.hotkey_modifiers, code, logical, pressed, paused);
        self.check_bridge_pointer();
    }

    pub fn record_modifier_key_event(
        &mut self,
        tracker: &mut crate::app::state::platform::KeyboardModifiers,
        physical: winit::keyboard::PhysicalKey,
        logical: &winit::keyboard::Key,
        state: winit::event::ElementState,
        paused: bool,
    ) {
        tracker.record_key_event(&mut self.hotkey_modifiers, physical, logical, state, paused);
        self.check_bridge_pointer();
    }

    pub fn is_key_held(&self, key: KeyCode) -> bool {
        self.keys_held.contains(&key)
    }

    pub fn only_planning_keys_held(&self) -> bool {
        self.keys_held
            .iter()
            .all(|key| self.planning.owns_key(*key))
    }

    pub fn is_camera_scroll_key_held(&self, arrow: KeyCode) -> bool {
        self.camera_scroll_keys.held(&self.keys_held, arrow)
    }

    pub fn press_held_key(&mut self, key: KeyCode) {
        self.keys_held.insert(key);
    }

    pub fn release_held_key(&mut self, key: KeyCode) {
        self.keys_held.remove(&key);
    }

    pub fn clear_held_keys(&mut self) {
        self.move_together_key = None;
        self.keys_held.clear();
    }

    pub fn follow_target(&self) -> Option<u64> {
        self.follow_target
    }

    pub fn set_follow_target(&mut self, target: Option<u64>) {
        self.follow_target = target;
    }

    pub fn clear_follow_target(&mut self) {
        self.follow_target = None;
    }

    pub fn camera_x(&self) -> f32 {
        self.camera_x
    }

    pub fn camera_y(&self) -> f32 {
        self.camera_y
    }

    pub fn set_camera_position(&mut self, x: f32, y: f32) {
        self.camera_x = x;
        self.camera_y = y;
        self.check_bridge_pointer();
    }

    pub fn zoom_level(&self) -> f32 {
        self.zoom.level()
    }

    pub fn zoom_target(&self) -> f32 {
        self.zoom.target()
    }

    pub(super) fn zoom_mut(&mut self) -> &mut crate::app::input::camera::ZoomMotion {
        &mut self.zoom
    }

    pub fn set_zoom_level(&mut self, level: f32) {
        self.zoom.set_level(level);
    }

    pub fn set_zoom_target(&mut self, target: f32) {
        self.zoom.set_target(target);
    }

    pub fn set_zoom_immediate(&mut self, level: f32) {
        self.zoom = crate::app::input::camera::ZoomMotion::new(level);
    }

    pub fn zoom_anchor_world(&self) -> [f32; 2] {
        self.zoom_anchor_world
    }

    pub fn zoom_anchor_screen(&self) -> [f32; 2] {
        self.zoom_anchor_screen
    }

    pub fn set_zoom_anchor(&mut self, world: [f32; 2], screen: [f32; 2]) {
        self.zoom_anchor_world = world;
        self.zoom_anchor_screen = screen;
    }

    pub fn offset_zoom_anchor_world(&mut self, dx: f32, dy: f32) {
        self.zoom_anchor_world[0] += dx;
        self.zoom_anchor_world[1] += dy;
    }

    #[cfg(test)]
    pub fn set_zoom_anchor_world_for_test(&mut self, world: [f32; 2]) {
        self.zoom_anchor_world = world;
    }

    #[cfg(feature = "video")]
    pub fn zoom_floor_override(&self) -> Option<f32> {
        self.zoom_floor_override
    }

    #[cfg(feature = "video")]
    pub fn set_zoom_floor_override(&mut self, floor: Option<f32>) {
        self.zoom_floor_override = floor;
    }

    pub fn cursor_x(&self) -> f32 {
        self.cursor_x
    }

    pub fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    pub fn set_cursor_position(&mut self, x: f32, y: f32) {
        self.cursor_x = x;
        self.cursor_y = y;
        self.check_bridge_pointer();
    }

    pub fn targeting_mode(&self) -> Option<&crate::app::types::TargetingMode> {
        self.targeting_mode.as_ref()
    }

    pub fn arm_super_weapon(&mut self, section: impl Into<String>) {
        self.bridge_picker = None;
        self.cancel_unit_target();
        self.targeting_mode = Some(crate::app::types::TargetingMode::SuperWeapon(
            section.into(),
        ));
        self.building_placement_preview = None;
    }

    pub fn clear_targeting_mode(&mut self) {
        self.targeting_mode = None;
        self.building_placement_preview = None;
    }

    /// Arm the foundation placement cursor for an offline Cheat Panel
    /// building order (no factory product behind it).
    pub fn arm_cheat_building_placement(&mut self, type_id: String, owner: InternedId) {
        self.bridge_picker = None;
        self.building_placement_preview = None;
        self.targeting_mode = Some(crate::app::types::TargetingMode::cheat_building_placement(
            type_id, owner,
        ));
    }

    pub fn follow_super_selection_writes(
        &mut self,
        events: &[crate::sim::world::SimSoundEvent],
        sim: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        local_owner: Option<&str>,
    ) {
        crate::app::match_runtime::super_selection::follow_selection_writes(
            &mut self.targeting_mode,
            events,
            sim,
            rules,
            local_owner,
        );
    }

    pub fn building_placement_preview(
        &self,
    ) -> Option<&crate::sim::production::BuildingPlacementPreview> {
        self.building_placement_preview.as_ref()
    }

    pub fn set_building_placement_preview(
        &mut self,
        preview: Option<crate::sim::production::BuildingPlacementPreview>,
    ) {
        self.building_placement_preview = preview;
    }

    pub fn clear_building_placement_preview(&mut self) {
        self.building_placement_preview = None;
    }

    pub fn selection_order(&self) -> &[u64] {
        &self.selection_order
    }

    pub fn selection_order_pending(&self) -> bool {
        matches!(self.selection_status, SelectionStatus::Pending(_))
    }

    /// Input can predict a selection before the matching simulation tick.
    /// Confirming the same IDs must leave a freshly armed click intact.
    fn install_selection_order(&mut self, order: Vec<u64>) {
        if (self.unit_target.is_some() || self.bridge_picker.is_some())
            && self.selection_order != order
        {
            self.bridge_picker = None;
            self.cancel_unit_target();
        }
        self.selection_order = order;
    }

    /// Keep the encounter order input already computed for a single gesture.
    /// A batch of pending gestures is reconciled from the live stream.
    pub(super) fn predict_selection_order(&mut self, order: Vec<u64>, contacts: Vec<u64>) {
        self.install_selection_order(order);
        self.selection_status = SelectionStatus::Pending(if self.selection_order_pending() {
            Vec::new()
        } else {
            contacts
        });
    }

    pub(super) fn predicted_selection_contacts(&self) -> &[u64] {
        match &self.selection_status {
            SelectionStatus::Pending(contacts) => contacts,
            _ => &[],
        }
    }

    pub(super) fn selection_order_is_current(&self, revision: u64, rules: Option<u64>) -> bool {
        self.selection_status == SelectionStatus::Current { revision, rules }
    }

    pub(super) fn commit_selection_order(
        &mut self,
        order: Vec<u64>,
        revision: u64,
        rules: Option<u64>,
    ) {
        self.install_selection_order(order);
        self.selection_status = SelectionStatus::Current { revision, rules };
    }

    pub fn replace_selection_order(&mut self, order: Vec<u64>, pending: bool) {
        self.install_selection_order(order);
        self.selection_status = if pending {
            SelectionStatus::Pending(Vec::new())
        } else {
            SelectionStatus::Unchecked
        };
    }

    pub fn clear_selection_order(&mut self) {
        self.bridge_picker = None;
        self.cancel_unit_target();
        self.selection_order.clear();
        self.selection_status = SelectionStatus::Unchecked;
    }

    #[cfg(test)]
    pub fn take_selection_order_for_test(&mut self) -> Vec<u64> {
        self.selection_status = SelectionStatus::Unchecked;
        std::mem::take(&mut self.selection_order)
    }

    /// Construct the match input owner with the ordinary startup defaults.
    pub fn new(hotkey_bindings: crate::app::input::hotkeys::HotkeyBindings) -> Self {
        Self {
            cursor_visibility: Default::default(),
            shown_cursor: Default::default(),
            software_cursor_animation: crate::app::input::cursor::CursorAnimation::new(),
            cursor_targets_seen: Default::default(),
            cursor_feedback_seen: Default::default(),
            minimap_press_button: None,
            minimap_drag: false,
            touch_mapper: crate::app::input::touch::TouchMouseMapper::new(),
            touch_force_fire: false,
            unit_target: None,
            attack_move_mode: false,
            cursor_from_touch: false,
            selection_state: BandBoxState::new(),
            selection_order: Vec::new(),
            selection_status: SelectionStatus::Unchecked,
            selection_voice_enabled: true,
            queued_order_mode: crate::app::types::OrderMode::Move,
            last_control_group_press: None,
            last_selection_click: None,
            build_repeat: Default::default(),
            flight_orders: Default::default(),
            follow_target: None,
            targeting_mode: None,
            armed_super_weapon_building: ArmedSuperWeaponBuilding::default(),
            skirmish_spawn: None,
            building_placement_preview: None,
            foundation_latch: FoundationLatch::default(),
            saved_building_placement: None,
            building_placement_submits: (0, None),
            camera_x: 0.0,
            camera_y: 0.0,
            pending_camera_scroll: Default::default(),
            zoom: crate::app::input::camera::ZoomMotion::new(1.0),
            #[cfg(feature = "video")]
            zoom_floor_override: None,
            zoom_anchor_world: [0.0, 0.0],
            zoom_anchor_screen: [0.0, 0.0],
            edge_scroll: crate::app::input::camera::EdgeScrollState::default(),
            tactical_mouse: crate::app::input::camera::TacticalMouseState::default(),
            view_bookmarks: crate::app::input::camera::ViewBookmarks::default(),
            cursor_x: 0.0,
            cursor_y: 0.0,
            cursor_zoom: None,
            last_cursor_window: None,
            keys_held: HashSet::new(),
            paused_at_last_event: false,
            released_while_paused: HashSet::new(),
            camera_scroll_keys: Default::default(),
            hotkey_bindings,
            controller_keys: false,
            hotkey_modifiers: ModifiersState::empty(),
            last_cheer_frame: -100,
            type_select: crate::app::types::TypeSelectInputState::default(),
            formation_line: super::formation_line::FormationLineState::default(),
            move_together_key: None,
            move_together_serial: 0,
            formation_locks: super::formation_lock::FormationLocks::default(),
            bridge_picker: None,
            planning: Default::default(),
            ferry: Default::default(),
            guard_zone: Default::default(),
            auto_repair: Default::default(),
            primary_rotation: Default::default(),
            category_navigation: Default::default(),
            cursor_coordinates: false,
            retail_screenshot_requested: false,
        }
    }

    /// AllToCheer536C00 ->730F30 first reads Session+300/A8B538 (local
    /// defeat), then uses wrapping ADD and a signed strict comparison
    /// against the binary frame. Refused input retains the prior;
    /// an admitted attempt writes the frame after issue, including a full
    /// OutList. Source and original executed histories: input_oracle/house_cheer.
    pub fn try_issue_cheer(
        &mut self,
        current_frame: i32,
        maximum_cheer_rate: i32,
        local_player_defeated: bool,
        issue: impl FnOnce() -> Option<u64>,
    ) -> Option<u64> {
        if local_player_defeated
            || self.last_cheer_frame.wrapping_add(maximum_cheer_rate) >= current_frame
        {
            return None;
        }
        let issued = issue();
        self.last_cheer_frame = current_frame;
        issued
    }

    /// ClearScene685640 and PostLoad6851D2 call734210, whose store734234
    /// resets84555C independently of the saved world's simulation frame.
    fn reset_cheer_clock(&mut self) {
        self.last_cheer_frame = -100;
    }

    /// The cursor in whole window pixels, rounded to nearest: the position the
    /// shell screens and the gadget layer hit-test with.
    pub fn cursor_px(&self) -> (i32, i32) {
        (self.cursor_x.round() as i32, self.cursor_y.round() as i32)
    }

    /// HouseClass::Manual_Place4FB852..4FB859 refuses every new entry while
    /// a building placement is pending. SelectClass has already played the
    /// click sound and queried the actual held object's builder.
    /// Source: tools/sidebar_oracle/cameo_order.md, ready-building histories.
    /// The caller clears selection and repair/sell only on first entry.
    pub fn begin_building_placement(
        &mut self,
        type_id: &str,
        product_id: u64,
        owner: InternedId,
    ) -> bool {
        let armed = self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_some();
        if armed {
            false
        } else {
            self.cancel_unit_target();
            self.bridge_picker = None;
            self.targeting_mode = Some(crate::app::types::TargetingMode::BuildingPlacement(
                BuildingPlacementTarget::new(type_id.to_string(), Some(product_id), owner),
            ));
            self.building_placement_preview = None;
            true
        }
    }

    /// Display4AAD30's building rung and Select6AADC9's own-factory prefix.
    /// Neither consumes the House factory's completed object. A selected
    /// superweapon has its own input owner and is outside this building rung.
    pub fn cancel_building_placement(&mut self) -> bool {
        // Both native client rungs require current product, not current type.
        // An expired product can leave an orphan type/foundation pending.
        if self.building_placement_issuer().is_none() {
            return false;
        }
        self.clear_building_placement()
    }

    /// Explicit House placement/abandon tails clear the type/foundation even
    /// when pointer expiry has already cleared the current product.
    pub fn clear_building_placement(&mut self) -> bool {
        if self
            .targeting_mode
            .as_ref()
            .and_then(crate::app::types::TargetingMode::as_building_placement)
            .is_none()
        {
            return false;
        }
        self.targeting_mode = None;
        self.building_placement_preview = None;
        true
    }

    /// BandBoxLeftUp4AB9B0 requires the current product, independently of
    /// current type/foundation. Product-only expiry leaves those two intact.
    pub fn building_placement_issuer(&self) -> Option<InternedId> {
        let Some(crate::app::types::TargetingMode::BuildingPlacement(target)) =
            &self.targeting_mode
        else {
            return None;
        };
        target.product_id().map(|_| target.owner())
    }

    /// Cheat cursors have a recipient but cannot issue factory placement orders.
    pub fn cheat_building_owner(&self) -> Option<InternedId> {
        let target = self.building_placement_view().current?;
        target.is_cheat().then(|| target.owner())
    }

    pub fn cheat_building_placement(&self) -> bool {
        self.cheat_building_owner().is_some()
    }

    /// DispatchPointerExpired7258D0 clears a matching current product
    /// without dropping its type or active foundation. Alive/Health is not
    /// this notification. Source: cameo_order.md product-only expiry history.
    pub fn building_placement_pointer_expired(&mut self, stable_id: u64) {
        if let Some(crate::app::types::TargetingMode::BuildingPlacement(target)) =
            &mut self.targeting_mode
            && target.product_id() == Some(stable_id)
        {
            target.clear_product_id();
        }
        // TacticalPointerExpired6DA57D..6DA5A5 drops the complete saved
        // transaction when its product matches, independently of current.
        if self
            .saved_building_placement
            .as_ref()
            .is_some_and(|saved| saved.target.product_id() == Some(stable_id))
        {
            self.saved_building_placement = None;
        }
    }

    /// BandBoxLeftUp4ABBD7 clears the tab reference before4ABBF5..4ABC5D
    /// transfers current placement to the one saved transaction and drops
    /// the active cursor, even if OutList is full. Returns `Some(product_id)`
    /// when a building placement was submitted so the caller can clear the
    /// sidebar's ready-building badge (`SidebarModel::clear_ready_building`).
    pub fn submit_building_placement(
        &mut self,
        pending_preview: Option<BuildingPlacementPreview>,
        category: Option<crate::sim::production::ProductionCategory>,
    ) -> Option<Option<u64>> {
        let mode = self.targeting_mode.take();
        match mode {
            Some(crate::app::types::TargetingMode::BuildingPlacement(target)) => {
                let cleared_product = target.product_id();
                self.building_placement_submits = (
                    self.building_placement_submits.0.wrapping_add(1),
                    Some(target.type_id().to_owned()),
                );
                self.saved_building_placement = Some(SavedBuildingPlacement {
                    target,
                    category,
                    retry_preview: self.building_placement_preview.take(),
                    pending_preview,
                });
                Some(cleared_product)
            }
            other => {
                self.targeting_mode = other;
                None
            }
        }
    }

    /// The pending grid's foundation: `SetPendingFoundation @ 0x004A8D50`
    /// marks the saved transaction's cells (flag 4) at the click, and
    /// HousePlace (`0x004FB328`, `0x004FB48F`) and PointerExpired
    /// (`0x006DA58C`) unmark them as they drop it.
    pub fn pending_building_placement_preview(&self) -> Option<&BuildingPlacementPreview> {
        self.saved_building_placement
            .as_ref()
            .and_then(|saved| saved.pending_preview.as_ref())
    }

    /// HousePlace4FB395..4FB49A restores the saved transaction, including an
    /// empty one left by an earlier success, and consumes the old backup.
    /// The caller recomputes the active preview from the actual cursor through
    /// the existing placement-preview owner after a nonempty restoration.
    pub fn retry_building_placement(&mut self) -> bool {
        self.clear_building_placement();
        let Some(saved) = self.saved_building_placement.take() else {
            return false;
        };
        self.bridge_picker = None;
        self.targeting_mode = Some(crate::app::types::TargetingMode::BuildingPlacement(
            saved.target,
        ));
        self.building_placement_preview = saved.retry_preview;
        true
    }

    /// HousePlace4FB328..4FB35A clears both current and saved building
    /// placement after successful Unlimbo and BuildingSlam.
    pub fn finish_building_placement(&mut self) {
        self.clear_building_placement();
        self.saved_building_placement = None;
    }

    /// Drop only a matching saved pending foundation after an early building
    /// PLACE refusal (`0x004FB0E0 -> 0x004FB512`), leaving any active cursor
    /// (`targeting_mode`) and any unrelated tab/cell pending foundation intact.
    pub fn drop_refused_saved_building_placement(
        &mut self,
        category: crate::sim::production::ProductionCategory,
        cell: (u16, u16),
    ) {
        if self.saved_building_placement.as_ref().is_some_and(|saved| {
            saved.category.is_none_or(|saved_cat| saved_cat == category)
                && saved
                    .pending_preview
                    .as_ref()
                    .is_none_or(|preview| (preview.rx, preview.ry) == cell)
        }) {
            self.saved_building_placement = None;
        }
    }

    /// Consume the ordered native lifecycle facts through this input owner.
    /// Returning true requests an actual-cursor preview refresh after retry.
    pub fn apply_lifecycle_output(
        &mut self,
        output: &crate::sim::world::LifecycleOutput,
        local_house: Option<InternedId>,
    ) -> bool {
        use crate::sim::world::LifecycleOutput;
        match *output {
            LifecycleOutput::BuildingPlacementRetry { owner } if local_house == Some(owner) => {
                return self.retry_building_placement();
            }
            LifecycleOutput::BuildingPlacementSucceeded { owner } if local_house == Some(owner) => {
                self.finish_building_placement();
            }
            // A non-sentinel building PLACE whose ready product or yard was
            // already gone resolves nothing to retry: drop only the matching
            // saved pending foundation without touching active targeting_mode.
            LifecycleOutput::BuildingPlacementRefused {
                owner,
                category,
                cell,
            } if local_house == Some(owner) => {
                self.drop_refused_saved_building_placement(category, cell);
            }
            LifecycleOutput::BuildingProductionAbandoned { owner }
            | LifecycleOutput::ConstructionYardCaptured { owner }
                if local_house == Some(owner) =>
            {
                self.clear_building_placement();
            }
            LifecycleOutput::ObjectPointerExpired { stable_id } => {
                self.building_placement_pointer_expired(stable_id);
                self.armed_super_weapon_building.clear_if(stable_id);
                if self.follow_target == Some(stable_id) {
                    self.follow_target = None;
                }
            }
            _ => {}
        }
        false
    }

    /// Discards all outgoing-world transient orders, latches, and entity-id
    /// caches. Shared by both new-world installation and saved-game restore so
    /// neither path can leak state from the previous world.
    fn reset_transient_world_state(&mut self) {
        self.reset_cheer_clock();
        self.attack_move_mode = false;
        self.reset_order_latches();
        self.planning.reset();
        self.formation_line = Default::default();
        self.move_together_key = None;
        self.formation_locks.clear();
        self.auto_repair = Default::default();
        self.primary_rotation = Default::default();
        self.ferry = Default::default();
        self.guard_zone = Default::default();
        self.build_repeat = Default::default();
        self.flight_orders = Default::default();
        self.skirmish_spawn = None;
        self.armed_super_weapon_building.clear();
        self.last_control_group_press = None;
        self.last_selection_click = None;
        self.building_placement_preview = None;
        self.saved_building_placement = None;
        self.building_placement_submits = (0, None);
        self.category_navigation.clear_candidates();
    }

    /// New-scenario installation discards all references into the outgoing world.
    pub fn reset_targeting_for_new_world(&mut self) {
        self.reset_transient_world_state();
        self.follow_target = None;
        self.foundation_latch = Default::default();
        self.targeting_mode = None;
    }

    pub fn building_placement_view(&self) -> BuildingPlacementInputView<'_> {
        BuildingPlacementInputView {
            current: self.targeting_mode.as_ref().and_then(|mode| match mode {
                crate::app::types::TargetingMode::BuildingPlacement(target) => Some(target),
                _ => None,
            }),
            saved_retry: self
                .saved_building_placement
                .as_ref()
                .map(|saved| &saved.target),
            current_preview_present: self.building_placement_preview.is_some(),
            saved_preview_present: self
                .saved_building_placement
                .as_ref()
                .is_some_and(|saved| saved.retry_preview.is_some()),
        }
    }

    pub fn minimap_press_active(&self) -> bool {
        self.minimap_press_button.is_some()
    }

    pub fn minimap_press_button(&self) -> Option<MouseButton> {
        self.minimap_press_button
    }

    pub fn note_minimap_drag(&mut self) {
        self.minimap_drag = true;
    }

    pub fn take_minimap_drag(&mut self) -> bool {
        std::mem::take(&mut self.minimap_drag)
    }

    pub fn begin_minimap_press(&mut self, button: MouseButton) -> bool {
        if self
            .minimap_press_button
            .is_some_and(|owner| owner != button)
        {
            return false;
        }
        self.minimap_press_button = Some(button);
        self.bridge_picker = None;
        self.minimap_drag = false;
        self.selection_state.cancel_drag();
        true
    }

    pub fn finish_minimap_press(&mut self, button: MouseButton) -> bool {
        if self.minimap_press_button != Some(button) {
            return false;
        }
        self.cancel_minimap_press();
        true
    }

    pub fn cancel_minimap_press(&mut self) {
        self.minimap_press_button = None;
        self.minimap_drag = false;
    }

    /// Deactivate683EB0/4AEAD0's drag/capture teardown: the tactical capture
    /// byte, the band rectangle and the minimap gesture. Armed cursor modes
    /// (building placement, superweapon targeting, repair/sell) and physical
    /// held-button state survive this call — the pause overlay cancels a drag,
    /// never a pending placement.
    pub fn cancel_tactical_drag(&mut self) {
        self.bridge_picker = None;
        // A cancelled classic drag never delivers its synthetic left-up.
        // Leave physical mouse buttons alone on ordinary pause transitions.
        #[cfg(any(target_os = "android", test))]
        if self.touch_mapper.classic.dragging() {
            self.tactical_mouse
                .record_physical_button(MouseButton::Left, false);
        }
        self.cancel_minimap_press();
        self.selection_state.cancel_drag();
        self.formation_line.cancel();
        self.tactical_mouse.cancel_mouse_drag();
        // The touch gesture is the mapper's; without this a finger still down
        // when the drag is torn down would deliver its release into the screen
        // that replaced it.
        self.touch_mapper.reset();
    }

    /// Follow the pause across window events. While paused (Esc menu, shared
    /// pause, radar movie) gameplay admits no key or modifier change, so a key
    /// let go then would stay held after the pause: scrolling by itself, or
    /// force-fire with no Ctrl down. Nothing more is admitted while paused;
    /// when the pause ends, the gameplay modifiers take the live ones and
    /// each key released meanwhile leaves `keys_held`, the scroll keys and
    /// type-select (without its tap). A key pressed again and still down
    /// stays held. `key` is this event's physical key edge, if it is one.
    /// VERA-only: native polls the current keys once its gates lift.
    pub fn track_pause(
        &mut self,
        paused: bool,
        live_modifiers: ModifiersState,
        key: Option<(KeyCode, bool)>,
    ) {
        if self.paused_at_last_event && !paused {
            self.hotkey_modifiers = live_modifiers;
            for released in std::mem::take(&mut self.released_while_paused) {
                self.camera_scroll_keys.release(released);
                self.keys_held.remove(&released);
                if let Some(scroll) = super::hotkeys::physical_scroll_key(released) {
                    self.keys_held.remove(&scroll);
                }
                if self.type_select.owns_key(released) {
                    self.type_select.clear_held();
                }
                self.formation_line.release_key(released);
                self.release_move_together(released);
            }
        }
        self.paused_at_last_event = paused;
        if paused && let Some((code, pressed)) = key {
            if pressed {
                self.released_while_paused.remove(&code);
            } else {
                self.released_while_paused.insert(code);
            }
        }
    }

    /// KeyboardClear 0x0054F720 empties the keyboard's queued-event ring.
    /// Lock_User_Input 0x00684240, Unlock_User_Input 0x00684290 and the page
    /// dialog (0x0077D861, 0x0077D895) call it; Lock and Unlock also zero the
    /// timed unlock frame 0x00B07784 (Main_Tick 0x0055DE79). Edges are
    /// synchronous in this app, so no ring exists; discard only app command
    /// latches. Physical key state remains owned by ordinary press/release
    /// delivery, not this bounded receipt.
    ///
    /// The held T stays: TypeSelect's latch 0x00B0FE65 is cleared only by
    /// its release (0x00732CC0), and while input is locked no key but Esc is
    /// queued (0x0054F212..0x0054F223), so a T let go during a lock still
    /// holds after it and band boxes select by type until T is pressed and
    /// released again.
    pub fn clear_command_latches(&mut self) {
        self.formation_line.clear_key();
        self.move_together_key = None;
        self.ferry.disarm();
        self.guard_zone.disarm();
        // A command-latch clear does not end the local planning mode. Keep
        // its physical release owner so an input lock cannot strand paths.
        self.reset_order_latches();
    }

    /// Capture the app-owned portion of a save at the same boundary as its
    /// Simulation. The existing selection owner decides whether its local
    /// order is provisional; this does not drain commands or alter selection.
    pub fn capture_saved_local_view(
        &self,
        simulation: &crate::sim::world::Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        sidebar: &crate::ui::sidebar::gadget_flash::SidebarGadgetState,
    ) -> Result<SavedLocalView, SavedLocalViewError> {
        let (order, pending) = crate::app::input::dispatch::selection_order_for_world(
            simulation,
            Some(rules),
            &self.selection_order,
            self.selection_order_pending(),
            &[],
        );
        let alive = |id: &u64| simulation.entities().get(*id).is_some();
        // A pending cheat order is transient. Its cursor must disappear with it.
        let targeting = match self.targeting_mode.as_ref() {
            Some(crate::app::types::TargetingMode::BuildingPlacement(target)) if !target.is_cheat() => {
                Some(SavedTargeting::BuildingPlacement {
                    type_id: target.type_id().to_owned(),
                    product_id: target.product_id().filter(alive),
                    owner: simulation.interner().resolve(target.owner()).to_owned(),
                })
            }
            Some(crate::app::types::TargetingMode::SuperWeapon(name)) => {
                Some(SavedTargeting::SuperWeapon(name.clone()))
            }
            _ => None,
        };
        SavedLocalView::new(
            self.view_bookmarks.saved_cells(),
            order,
            pending,
            self.follow_target.filter(alive),
            SavedCursorModes {
                repair: sidebar.repair_mode_on,
                sell: sidebar.sell_mode_on,
                // Active YR PlanMgr is outside Mouse's saved Display body.
                planning: false,
                targeting,
                command_bar_closed: sidebar.command_bar_closed,
                foundation: self.foundation_latch.saved(),
            },
        )
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "pointer_resolution_tests.rs"]
mod pointer_resolution_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "saved_local_view_tests.rs"]
mod saved_local_view_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "house_cheer_tests.rs"]
mod house_cheer_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "house_cheer_retail_tests.rs"]
mod house_cheer_retail_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod double_click_tests {
    use super::*;

    /// The modern-RTS double-click is a `RightClickOrders` extension: with the
    /// option off, or after a click it does not admit, no chain accumulates,
    /// and a pair ends it so the next click starts over. Times and the point are far inside any host window.
    #[test]
    fn right_click_orders_double_click_pairs_quick_same_spot_selection_clicks_only() {
        let mut input = MatchInputState::new(Default::default());
        let start: vera20k_gui::UiMs = 1_000;
        let point = (120, 80);
        let shortly = |millis| start + millis;
        assert!(!input.note_tactical_selection_click(false, start, point));
        assert!(!input.note_tactical_selection_click(false, shortly(5), point));
        assert!(!input.note_tactical_selection_click(true, start, point));
        assert!(input.note_tactical_selection_click(true, shortly(5), point));
        assert!(!input.note_tactical_selection_click(true, shortly(10), point));
        // A Shift-click between two plain clicks ends the chain.
        assert!(!input.note_tactical_selection_click(false, shortly(15), point));
        assert!(!input.note_tactical_selection_click(true, shortly(20), point));
    }

    /// The command bar's attack-move toggle holds
    /// through the latch reset that ends each order; the chord does not.
    #[test]
    fn attack_move_mode_outlasts_the_order_latches_and_the_chord_does_not() {
        use crate::app::types::OrderMode;
        let mut input = MatchInputState::new(Default::default());
        assert_eq!(input.queued_order_mode(), OrderMode::Move);
        input.toggle_attack_move_mode();
        assert!(input.attack_move_mode());
        assert_eq!(input.queued_order_mode(), OrderMode::AttackMove);
        assert!(!input.attack_move_chord());
        input.reset_order_latches();
        assert_eq!(input.queued_order_mode(), OrderMode::AttackMove);
        input.set_queued_order_mode(OrderMode::AttackMove);
        assert!(input.attack_move_chord());
        input.reset_order_latches();
        assert!(!input.attack_move_chord());
        input.toggle_attack_move_mode();
        assert_eq!(input.queued_order_mode(), OrderMode::Move);
        // A new match starts without it.
        input.toggle_attack_move_mode();
        input.reset_targeting_for_new_world();
        assert!(!input.attack_move_mode());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod unit_target_tests {
    use super::*;
    use crate::app::types::OrderMode;

    #[test]
    fn right_click_consumes_only_the_pending_panel_order() {
        let mut input = MatchInputState::new(Default::default());
        let mut sidebar = crate::ui::sidebar::gadget_flash::SidebarGadgetState::default();
        input.replace_selection_order(vec![2, 4], false);
        for target in [UnitTarget::ForceFire, UnitTarget::Advance] {
            input.arm_unit_target(target);
            assert!(input.cancel_pointer_mode(&mut sidebar));
            assert_eq!(input.selection_order(), &[2, 4]);
            assert!(!input.force_fire_armed() && !input.attack_move_chord());
            assert!(!input.cancel_pointer_mode(&mut sidebar));
        }
    }

    #[test]
    fn confirming_the_same_selection_keeps_a_target_but_changing_it_cancels() {
        for target in [UnitTarget::ForceFire, UnitTarget::Advance] {
            let mut input = MatchInputState::new(Default::default());
            input.predict_selection_order(vec![2, 4], vec![]);
            input.arm_unit_target(target);
            input.commit_selection_order(vec![2, 4], 1, None);
            assert_eq!(input.unit_target, Some(target));
            input.predict_selection_order(vec![3], vec![]);
            assert_eq!(input.unit_target, None);
            input.arm_unit_target(target);
            input.commit_selection_order(vec![4], 2, None);
            assert_eq!(input.unit_target, None);
            input.arm_unit_target(target);
            input.replace_selection_order(vec![2, 4], true);
            assert_eq!(input.unit_target, None);
            input.arm_unit_target(target);
            input.clear_selection_order();
            input.replace_selection_order(vec![2, 4], false);
            assert!(!input.force_fire_armed() && !input.attack_move_chord());
            assert_eq!(input.queued_order_mode(), OrderMode::Move);
        }
    }

    #[test]
    fn a_one_click_order_does_not_replace_a_held_modifier_or_the_bar_toggle() {
        let mut input = MatchInputState::new(Default::default());
        input.hotkey_modifiers = ModifiersState::CONTROL;
        input.toggle_attack_move_mode();
        input.arm_unit_target(UnitTarget::ForceFire);
        assert!(input.force_fire_armed() && !input.touch_force_fire());
        assert_eq!(input.queued_order_mode(), OrderMode::Move);
        assert!(input.cancel_unit_target());
        assert!(!input.cancel_unit_target());
        assert!(input.hotkey_modifiers().control_key());
        assert!(input.attack_move_mode() && !input.attack_move_chord());
        assert_eq!(input.queued_order_mode(), OrderMode::AttackMove);
        input.arm_unit_target(UnitTarget::Advance);
        assert!(input.attack_move_chord());
        input.reset_order_latches();
        assert!(input.attack_move_mode() && !input.attack_move_chord());
        input.arm_unit_target(UnitTarget::ForceFire);
        input.set_queued_order_mode(OrderMode::AttackMove);
        assert!(!input.force_fire_armed() && input.attack_move_chord());
        input.arm_unit_target(UnitTarget::ForceFire);
        input.reset_targeting_for_new_world();
        assert!(!input.force_fire_armed() && !input.attack_move_mode());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod pause_resync_tests {
    use super::*;

    #[test]
    fn keys_and_modifiers_released_while_paused_are_not_held_after_the_pause() {
        let mut input = MatchInputState::new(Default::default());
        let now = crate::util::time::Instant::now();
        // Held going into the pause: Ctrl, an arrow, a second arrow, T.
        input.hotkey_modifiers = ModifiersState::CONTROL;
        input.keys_held.insert(KeyCode::ArrowLeft);
        input.keys_held.insert(KeyCode::ArrowUp);
        input.type_select.press(KeyCode::KeyT, now, false);
        input.track_pause(true, ModifiersState::CONTROL, None);
        // Released under the Esc menu; the pause itself changes nothing.
        input.track_pause(
            true,
            ModifiersState::empty(),
            Some((KeyCode::ControlLeft, false)),
        );
        input.track_pause(
            true,
            ModifiersState::empty(),
            Some((KeyCode::ArrowLeft, false)),
        );
        input.track_pause(true, ModifiersState::empty(), Some((KeyCode::KeyT, false)));
        assert!(input.keys_held.contains(&KeyCode::ArrowLeft));
        assert_eq!(input.hotkey_modifiers, ModifiersState::CONTROL);
        // The first event after the pause applies the live state.
        input.track_pause(false, ModifiersState::empty(), None);
        assert!(input.hotkey_modifiers.is_empty());
        assert!(!input.keys_held.contains(&KeyCode::ArrowLeft));
        assert!(!input.type_select.held());
        assert!(
            input.keys_held.contains(&KeyCode::ArrowUp),
            "a key still down keeps scrolling"
        );
    }

    #[test]
    fn touch_force_fire_cannot_toggle_endless_production() {
        let mut input = MatchInputState::new(Default::default());
        input.touch_force_fire = true;
        for shift in [ModifiersState::empty(), ModifiersState::SHIFT] {
            input.hotkey_modifiers = shift;
            assert!(crate::app::input::dispatch::is_ctrl_held(&input));
            assert!(!input.endless_build_requested(false));
            assert!(input.endless_build_requested(true));
        }
        input.touch_force_fire = false;
        input.hotkey_modifiers = ModifiersState::CONTROL;
        assert!(input.endless_build_requested(false));
    }

    #[test]
    fn minimap_drag_flag_resets_across_press_lifecycle() {
        let mut input = MatchInputState::new(Default::default());
        assert!(!input.take_minimap_drag());
        assert!(input.begin_minimap_press(MouseButton::Left));
        input.note_minimap_drag();
        assert!(input.take_minimap_drag());
        assert!(!input.take_minimap_drag(), "consumed on first take");
        input.note_minimap_drag();
        input.cancel_minimap_press();
        assert!(!input.take_minimap_drag(), "cleared on cancel");
        input.note_minimap_drag();
        assert!(input.begin_minimap_press(MouseButton::Left));
        assert!(!input.take_minimap_drag(), "cleared on fresh press");
    }

    #[test]
    fn new_world_reset_and_pointer_expiry_clear_all_outgoing_world_references() {
        let mut input = MatchInputState::new(Default::default());
        input.set_follow_target(Some(42));
        input.foundation_latch = FoundationLatch::from_saved(Some(((8, 9), true)));
        input.armed_super_weapon_building.arm("NukeSpecial", Some(77));
        input.record_control_group_press(Some((2, crate::util::time::Instant::now())));
        input.toggle_attack_move_mode();
        input.touch_force_fire = true;
        input.move_together_key = Some(KeyCode::KeyG);
        input.formation_locks.lock(&[(10, (5, 5)), (11, (6, 5))]);
        input.ferry.add(crate::app::input::ferry::FerryRoute::new(
            10,
            (5, 5),
            (12, 12),
            1,
            0,
        ));
        input.auto_repair.orders(&[77], 1, 20);

        // Pointer expiry drops matching armed SW provider and follow target.
        input.apply_lifecycle_output(
            &crate::sim::world::LifecycleOutput::ObjectPointerExpired { stable_id: 77 },
            None,
        );
        assert_eq!(input.armed_super_weapon_building.take_for("NukeSpecial"), None);
        assert_eq!(input.follow_target(), Some(42));
        input.apply_lifecycle_output(
            &crate::sim::world::LifecycleOutput::ObjectPointerExpired { stable_id: 42 },
            None,
        );
        assert_eq!(input.follow_target(), None);

        // Re-arm and confirm new-world reset wipes outgoing world fields while
        // preserving process-lifetime category-navigation latches.
        input.set_follow_target(Some(42));
        input.armed_super_weapon_building.arm("NukeSpecial", Some(77));
        input.building_placement_submits = (3, Some("GAPOWR".to_owned()));
        input
            .category_navigation_mut()
            .seed_for_test(vec![99], Some(2), Some(1));
        input.reset_targeting_for_new_world();

        assert_eq!(input.follow_target(), None);
        assert_eq!(input.foundation_latch.saved(), None);
        assert_eq!(input.armed_super_weapon_building.take_for("NukeSpecial"), None);
        assert_eq!(input.building_placement_submits(), (0, None));
        assert_eq!(input.last_control_group_press(), None);
        assert!(!input.attack_move_mode());
        assert_eq!(input.queued_order_mode(), crate::app::types::OrderMode::Move);
        assert!(!input.touch_force_fire());
        assert_eq!(input.move_together_key, None);
        assert!(!input.formation_locks.is_one_formation(&[10, 11]));
        assert!(!input.ferry.armed());
        assert!(!input.ferry.has_routes());
        assert_eq!(input.auto_repair.orders(&[77], 2, 20), vec![77]);
        let (candidates, health_cat, vet_cat) = input.category_navigation().navigation_view();
        assert!(
            candidates.is_empty(),
            "outgoing-world category candidates must clear on reset"
        );
        assert_eq!(
            health_cat,
            Some(2),
            "process-lifetime health category latch must survive world reset"
        );
        assert_eq!(
            vet_cat,
            Some(1),
            "process-lifetime veterancy category latch must survive world reset"
        );
    }
}
