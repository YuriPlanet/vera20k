//! Shared type definitions and constants used across app_* modules.
//!
//! These types were extracted from the render/input glue because multiple sibling
//! modules (input::cursor, input::dispatch, input::entity_pick,
//! presentation::ui_overlays, etc.)
//! depend on them. Centralizing them here avoids coupling unrelated modules
//! to the rendering orchestration file.
//!
//! ## Dependency rules
//! - Part of the app layer — no sim/render dependencies.

use crate::util::time::{Duration, Instant};

use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, KeyLocation};

/// IME state/target vocabulary re-exported at the Leaf vocabulary path so
/// layers below `Entry` never reach through `app::state` or `input::ime`.
pub use crate::app::state::platform::ime::{COMPOSITION_RGB, ImeState, ImeTarget};

/// One in-game keyboard edge (press or release) delivered to chat, menus, and
/// hotkey dispatch.
pub struct InGameKeyEdge<'a> {
    pub physical: KeyCode,
    pub logical: &'a Key,
    pub unmodified: &'a Key,
    pub location: KeyLocation,
    pub state: ElementState,
    pub repeat: bool,
    /// The characters the press types (WM_CHAR), for the chat edit.
    pub text: Option<&'a str>,
}

/// Background clear color — black, matching the shroud/fog of war in RA2.
/// Areas outside the isometric terrain diamond are not visible in the original game.
pub const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

/// Fixed deterministic simulation rate — re-exported from util::fixed_math.
pub const SIM_TICK_HZ: u32 = crate::util::fixed_math::SIM_TICK_HZ;
/// Integer tick duration used by deterministic step execution. It paces the
/// client's frames; the simulated clock itself counts native logic frames
/// (`ScenarioSession::total_sim_ms`), so a step of 22 ms does not make a
/// simulation second shorter than one stepped at 66 ms.
pub const SIM_TICK_MS: u32 = 1000 / SIM_TICK_HZ;

/// Next right-click order mode selected via hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderMode {
    Move,
    AttackMove,
}

/// Local edge state for the retail TypeSelect command.
///
/// The command is unusual among the keyboard actions: the press arms a held
/// mode, mouse selection consults that mode while the key remains down, and
/// the release performs the tap action only when it arrives within 500 ms.
/// This is presentation/input state, never lockstep simulation state.
#[derive(Debug, Default)]
pub struct TypeSelectInputState {
    pressed_at: Option<Instant>,
    physical_key: Option<KeyCode>,
    selection_mode: SelectionNavigationMode,
    across_map: bool,
    last_outcome: Option<TypeSelectOutcome>,
}

/// Shared native B0FE54 mode; ordinary selection clears it (731D00).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum SelectionNavigationMode {
    #[default]
    Ordinary,
    Combatant,
    Type,
    Health,
    Veterancy,
}

/// Health733380 and Veterancy7336C0 share a retained source vector but keep
/// independent last categories and restore distinct selection modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryNavigationKind {
    Health,
    Veterancy,
}

impl CategoryNavigationKind {
    fn selection_mode(self) -> SelectionNavigationMode {
        match self {
            Self::Health => SelectionNavigationMode::Health,
            Self::Veterancy => SelectionNavigationMode::Veterancy,
        }
    }
}

impl TypeSelectInputState {
    pub fn held(&self) -> bool {
        self.pressed_at.is_some()
    }

    pub fn across_map(&self) -> bool {
        self.across_map
    }

    pub fn last_outcome(&self) -> Option<TypeSelectOutcome> {
        self.last_outcome
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_across_map_for_test(&mut self, across_map: bool) {
        self.across_map = across_map;
    }

    pub fn owns_key(&self, physical_key: KeyCode) -> bool {
        self.physical_key == Some(physical_key)
    }

    /// Arm on the first press edge. Auto-repeat and duplicate press events do
    /// not move the timestamp.
    pub fn press(&mut self, physical_key: KeyCode, now: Instant, repeat: bool) {
        if repeat || self.pressed_at.is_some() {
            return;
        }
        self.pressed_at = Some(now);
        self.physical_key = Some(physical_key);
    }

    /// Clear the matching held edge and report whether the release is a tap.
    pub fn release(&mut self, physical_key: KeyCode, now: Instant) -> bool {
        if self.physical_key != Some(physical_key) {
            return false;
        }
        self.physical_key = None;
        let Some(pressed_at) = self.pressed_at.take() else {
            return false;
        };
        now.saturating_duration_since(pressed_at) <= Duration::from_millis(500)
    }

    pub fn clear_held(&mut self) {
        self.pressed_at = None;
        self.physical_key = None;
    }

    /// TypeSelect's scope byte persists independently of SelectionMode. A held
    /// batch consumes the old scope first; its successful Select then resets
    /// SelectionMode, so a following short-release tap must restart on-screen.
    pub fn note_successful_selection_mutation(&mut self, clear_scope: bool) {
        self.selection_mode = SelectionNavigationMode::Ordinary;
        if clear_scope {
            self.across_map = false;
            self.last_outcome = None;
        }
    }

    pub fn prepare_tap_scope(&mut self) {
        if self.selection_mode != SelectionNavigationMode::Type {
            self.across_map = false;
        }
    }

    pub fn finish_tap(&mut self, outcome: TypeSelectOutcome, across_map: bool) {
        self.selection_mode = SelectionNavigationMode::Type;
        self.across_map = across_map;
        self.last_outcome = Some(outcome);
    }

    /// P732280 uses mode1; TypeSelect732950 uses mode2. They share only
    /// B0FE64's scope byte. Switching commands restarts the screen preflight.
    pub fn prepare_combatant_scope(&mut self) {
        if self.selection_mode != SelectionNavigationMode::Combatant {
            self.across_map = false;
        }
    }

    pub fn finish_combatant_selection(
        &mut self,
        outcome: TypeSelectOutcome,
        across_map: bool,
    ) {
        self.selection_mode = SelectionNavigationMode::Combatant;
        self.across_map = across_map;
        self.last_outcome = Some(outcome);
    }

    pub fn reset_scope(&mut self) {
        self.note_successful_selection_mutation(true);
    }

    pub fn category_navigation_continues(&self, kind: CategoryNavigationKind) -> bool {
        self.selection_mode == kind.selection_mode()
    }

    /// Read-only capture projection of the existing native mode/scope owner.
    /// P mode1, T mode2, Health mode3 and Y mode4 share one scope byte.
    pub fn selection_scope_view(&self) -> (&'static str, bool, Option<&'static str>) {
        let mode = match self.selection_mode {
            SelectionNavigationMode::Ordinary => "ordinary",
            SelectionNavigationMode::Combatant => "combatant",
            SelectionNavigationMode::Type => "type",
            SelectionNavigationMode::Health => "health",
            SelectionNavigationMode::Veterancy => "veterancy",
        };
        (
            mode,
            self.across_map,
            self.last_outcome.map(TypeSelectOutcome::csf_key),
        )
    }

    /// Health733380 /Y7336C0 restore mode3/4 after Select resets
    /// the mode. Neither writes the P/T map byte B0FE64.
    pub fn finish_category_navigation(
        &mut self,
        kind: CategoryNavigationKind,
        has_candidates: bool,
    ) {
        self.note_successful_selection_mutation(false);
        self.last_outcome = None;
        if has_candidates {
            self.selection_mode = kind.selection_mode();
        }
    }
}

/// Localized HUD outcomes emitted by the native TypeSelect action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeSelectOutcome {
    Empty,
    Map,
    Screen,
}

impl TypeSelectOutcome {
    pub const fn csf_key(self) -> &'static str {
        match self {
            Self::Empty => "MSG:NothingSelected",
            Self::Map => "MSG:SelAcrossMap",
            Self::Screen => "MSG:SelAcrossScreen",
        }
    }
}

/// The rate limit `[0x00825C88]`: a taunt is sent at most once per 5000 ms
/// of `timeGetTime`.
const TAUNT_INTERVAL_MS: i32 = 5000;

/// The process-static `timeGetTime` of the last sent taunt, `[0x00825C88]`.
/// It starts at -1 (`None`) and nothing resets it between games; its only
/// writer runs once every gate has passed (`0x005363C6`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TauntClock {
    last_ms: Option<u32>,
}

impl TauntClock {
    /// `last == -1 || now - last > 5000`: a 32-bit subtraction and a signed
    /// compare (`0x0053638C..0x00536394`), so the gap survives the
    /// `timeGetTime` wrap.
    pub fn admits(self, now_ms: u64) -> bool {
        self.last_ms
            .is_none_or(|last| (now_ms as u32).wrapping_sub(last) as i32 > TAUNT_INTERVAL_MS)
    }

    pub fn sent(&mut self, now_ms: u64) {
        self.last_ms = Some(now_ms as u32);
    }
}

/// Where a record draws and is picked, in world screen pixels: the column
/// from its body down to anything it draws below it. The object loop's
/// pass-by (`instances::PassByWindow`) and the cursor pick's pre-filter
/// (`entity_pick`) read it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenSpan {
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Last presented world-pixel anchors of interpolated mobile units, by entity
/// stable id (`presentation::unit_motion::UnitMotion::painted_anchors`).
#[derive(Clone, Debug, Default)]
pub struct PaintedAnchors {
    pub units: crate::util::lookup_hash::LookupMap<u64, [f32; 2]>,
    /// Where VERA's radar contacts show (`presentation::radar_coverage`), each
    /// by the id of the unseen object it stands for.
    pub radar_contacts: std::collections::BTreeMap<u64, PaintedContact>,
    /// How far from one the pointer still picks it.
    pub radar_contact_reach: f32,
}

/// The displayed estimate in the two coordinate systems used for picking.
#[derive(Clone, Copy, Debug)]
pub struct PaintedContact {
    pub world: [f32; 2],
    pub map: [f32; 2],
}

/// Only the hover animation needs an identity. Orders use the estimated cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RadarContact {
    pub stable_id: u64,
    pub cell: (u16, u16),
}

impl PaintedAnchors {
    pub fn nearest_contact(
        &self,
        pointer: [f32; 2],
        reach: f32,
        project: impl Fn(&PaintedContact) -> [f32; 2],
    ) -> Option<RadarContact> {
        self.radar_contacts
            .iter()
            .filter_map(|(&stable_id, contact)| {
                let [x, y] = project(contact);
                let distance = (x - pointer[0]).powi(2) + (y - pointer[1]).powi(2);
                (distance < reach * reach).then_some((distance, stable_id, contact.map))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, stable_id, [x, y])| RadarContact {
                stable_id,
                cell: (x as u16, y as u16),
            })
    }
}

// Cursor identity and software-cursor DTOs are render-owned (F06);
// re-exported so app consumers keep their paths.
pub use crate::render::cursor_atlas::{CursorId, SoftwareCursor, SoftwareCursorSequence};

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn health_and_type_navigation_share_selection_mode_reset() {
        let mut input = TypeSelectInputState::default();
        input.finish_category_navigation(CategoryNavigationKind::Health, true);
        assert!(input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_tap(TypeSelectOutcome::Map, true);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_category_navigation(CategoryNavigationKind::Health, true);
        assert!(input.across_map);
        input.note_successful_selection_mutation(false);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        input.finish_category_navigation(CategoryNavigationKind::Veterancy, true);
        assert!(input.category_navigation_continues(CategoryNavigationKind::Veterancy));
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Health));
        assert!(input.across_map);
        input.finish_category_navigation(CategoryNavigationKind::Veterancy, false);
        assert!(!input.category_navigation_continues(CategoryNavigationKind::Veterancy));
    }

    #[test]
    fn item83_type_select_release_window_is_inclusive_and_repeat_does_not_rearm() {
        let start = Instant::now();
        let mut state = TypeSelectInputState::default();
        state.press(KeyCode::KeyT, start, false);
        state.press(KeyCode::KeyT, start + Duration::from_millis(400), true);
        assert!(state.release(KeyCode::KeyT, start + Duration::from_millis(500)));

        state.press(KeyCode::KeyT, start, false);
        assert!(!state.release(KeyCode::KeyT, start + Duration::from_millis(501)));
        assert!(!state.held());
    }
}

/// Eight compass directions used for edge-scroll cursor selection.
/// Each direction selects one row of the compiled cursor descriptor table:
/// rows 1..8 while the view can still scroll, rows 9..16 when it cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDir {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorFeedbackKind {
    /// Native Action0: normal arrow, without a move or attack action.
    Default,
    /// Empty-selection hover over a selectable object. gamemd's
    /// `DetermineAction` (`0x00692610`) runs its no-selection arm when the
    /// selection is empty: the object under the cursor, once it passes the
    /// TechnoClass selectable test (vtable `+0x138`, `0x005F6C30`) and the
    /// two flag gates, answers action 7 — row 17, the Select cursor (frames
    /// 18-30) — with no ownership test, so own and enemy alike show it. Not
    /// `FriendlyUnit`'s select — that one is the with-selection answer of the
    /// same row.
    Select,
    Move,
    AttackMove,
    GuardArea,
    FriendlyUnit,
    FriendlyStructure,
    EnemyUnit,
    EnemyStructure,
    EnemyOutOfRange,
    /// Harvest — a miner over ore. The action switch sends this to the same
    /// cursor row as an out-of-range attack.
    Harvest,
    Invalid,
    PlaceValid,
    PlaceInvalid,
    /// Edge-scroll arrow shown on the one-pixel outer window edge.
    Scroll(ScrollDir),
    /// Directional barred edge-scroll arrow when the tactical clamp removes
    /// every requested movement component.
    ScrollBlocked(ScrollDir),
    /// The right-drag map pan's own cursor, shown for as long as the drag owns
    /// the camera. Distinct from edge scroll: the pan holds the mouse capture,
    /// which is exactly what stops edge scroll running.
    Pan,
    /// The pan cursor's directional variant, shown when the map cannot scroll
    /// any further the way the table's blocked-direction mask points.
    PanBlocked(ScrollDir),
    /// Radar (minimap) cursor — the payload is one of the descriptor table's
    /// mini frame sets. The original's RadarClass mouse handler (`0x006539D0`)
    /// asks `SetCursorFromAction` (`0x004AAE90`) with `mini = 1`. The normal
    /// action switch picks the row on revealed cells; its shroud branch uses
    /// byte table `0x004AB838` and jump table `0x004AB7D0` instead.
    /// Its default is row 0's mini set, the plain arrow (frame 1): the
    /// keep-table filter (`0x00653F04`) drops every action outside
    /// {1,2,3,5,6,9,16,20,26,38,41,65,66,67,72} to row 0, and the
    /// fallthrough exit is `SetCursorRow(0, mini = 1)` at `0x00653D62`.
    Minimap(CursorId),
    /// Deploy/undeploy cursor — shown when a Deployer unit hovers over itself.
    Deploy,
    NoDeploy,
    /// Enter cursor — garrison, capture, board transport, sabotage, grind.
    Enter,
    /// Tunnel entrance (35) uses the Enter row and the radar drops its action.
    EnterTunnel,
    /// Grind (11) shares Enter's cursor but is excluded by the radar keep table.
    Grind,
    /// NoEnter cursor (action 0x1F, row 0x1A at `0x004AB382`).
    NoEnter,
    /// Tote cursor (action 0x11): a Carryall over a Unit it may lift.
    Tote,
    /// Heal (action 0x1B): a healer infantryman over a damaged ally without
    /// Ares, whose arm sets its own cursor.
    Heal,
    /// Engineer action28 damage cursor. Its uncommon authored-threshold
    /// display route remains outside the ordinary repair cursor proof.
    EngineerDamage,
    /// Engineer object action29/32: shared normal Repair/NoRepair rows.
    RepairAction(bool),
    /// C4 plant cursor — SEAL/Tanya/PTROOP hovering a CanC4 enemy structure
    /// (action 0x10 in gamemd, distinct mouse.shp frames from Enter).
    Demolish,
    /// Weapon SabotageCursor action64 shares C4's drawing (16), but radar
    /// excludes64. Its click remains an ordinary Attack mission.
    WeaponDemolish,
    /// Weapon MigAttackCursor, action71; still an ordinary Attack command.
    AirStrike,
    /// Crazy Ivan bomb cursor (action 0x35 `IvanBomb`, cursor row 38).
    IvanBomb,
    /// Native action54 shares NoMove's drawing but is excluded by radar's
    /// keep table, unlike ordinary NoMove (2).
    NoIvanBomb,
    /// Engineer defuse cursor (action 0x39 `DisarmBomb`, cursor row 59).
    DisarmBomb,
    /// A bomb carrier's own Detonate (action 0x37, cursor row 52, the
    /// Demolish frames; `0x004AB5CD`).
    Detonate,
    /// Power mode (Ares' TogglePower command): `true` = an own building the
    /// click switches off or on (action 0x21), `false` = NoTogglePower (0x22).
    TogglePower(bool),
    /// Repair cursor mode active (sidebar wrench). `true` = an own building is
    /// under the cursor (wrench), `false` = no eligible target (no-repair).
    RepairMode(bool),
    /// Sell cursor mode active (sidebar dollar). `true` = an own building is
    /// under the cursor (sell), `false` = no eligible target (no-sell).
    SellMode(bool),
    /// Ares 3.0 DisplayClass_ChooseAction_CanSell (10057E70, hook 0x6929FC):
    /// sell mode over the player's own Unit or Aircraft that can be sold
    /// (`production::foot_can_be_sold`) answers action 0xD, SellUnit, while
    /// Ares plays.
    SellUnit,
    /// Superweapon targeting reticle — shown while a charged SW is armed
    /// and the cursor is over the tactical map. Payload is the per-SW
    /// CursorId resolved from the `Action=` INI string.
    SuperWeaponTarget(CursorId),
    /// Beacon placement mode with nothing selected: action 0x3C, row 0x4E
    /// (`0x004AB754` revealed, `0x004AB3DB` shrouded).
    PlaceBeacon,
    /// Ares 3.0: a What_Action answer drawn with the `[MouseCursors]` entry
    /// (this index) its hooks chose, where that entry draws other frames than
    /// the answer's stock row (`app::input::ares_cursor::tactical`).
    AresAction(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverTargetKind {
    FriendlyUnit,
    FriendlyStructure,
    EnemyUnit,
    EnemyStructure,
    HiddenEnemy,
}

/// Client-side handles installed by ManualPlace4FB840. The House factory
/// remains the owner of the completed object; these are cursor references,
/// not a second ready-object registry. Type is independent of product pointer
/// lifetime in DispatchPointerExpired7258D0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingPlacementTarget {
    type_id: String,
    product_id: Option<u64>,
    /// House+30 at4FB8C4 is captured as the existing command House identity.
    owner: crate::sim::intern::InternedId,
    /// Offline Cheat Panel placement has no factory product; it reuses the
    /// same placement grid/latch/ghost with a relaxed admission authority.
    cheat: bool,
}

impl BuildingPlacementTarget {
    pub fn new(
        type_id: String,
        product_id: Option<u64>,
        owner: crate::sim::intern::InternedId,
    ) -> Self {
        Self {
            type_id,
            product_id,
            owner,
            cheat: false,
        }
    }

    pub fn new_cheat(type_id: String, owner: crate::sim::intern::InternedId) -> Self {
        Self {
            type_id,
            product_id: None,
            owner,
            cheat: true,
        }
    }

    pub fn is_cheat(&self) -> bool {
        self.cheat
    }

    pub fn type_id(&self) -> &str {
        &self.type_id
    }

    pub fn product_id(&self) -> Option<u64> {
        self.product_id
    }

    pub fn clear_product_id(&mut self) {
        self.product_id = None;
    }

    pub fn owner(&self) -> crate::sim::intern::InternedId {
        self.owner
    }
}

/// Mutually-exclusive cursor-on-tactical-map targeting modes.
///
/// Building placement and superweapon targeting cannot both be active at
/// once. Arming one clears the other; right-click clears the active mode.
/// Ordinary Options/Escape opens the menu while retaining the armed cursor.
/// The variant payload is the type_id (interned section name) the
/// targeting refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetingMode {
    /// Ready building waiting to be placed on the tactical map.
    /// Type and cursor handles owned by the match input machine.
    BuildingPlacement(BuildingPlacementTarget),
    /// Charged superweapon waiting for a target cell.
    /// Payload: SW INI section name (e.g., "LightningStormSpecial").
    SuperWeapon(String),
}

impl TargetingMode {
    /// Arm the foundation placement cursor for an offline Cheat Panel
    /// building order, with no factory product behind it.
    pub fn cheat_building_placement(
        type_id: String,
        owner: crate::sim::intern::InternedId,
    ) -> Self {
        Self::BuildingPlacement(BuildingPlacementTarget::new_cheat(type_id, owner))
    }

    pub fn as_building_placement(&self) -> Option<&str> {
        match self {
            Self::BuildingPlacement(target) => Some(target.type_id()),
            _ => None,
        }
    }

    pub fn as_super_weapon(&self) -> Option<&str> {
        match self {
            Self::SuperWeapon(s) => Some(s.as_str()),
            _ => None,
        }
    }
}
