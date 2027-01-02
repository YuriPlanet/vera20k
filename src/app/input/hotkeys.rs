//! Retail keyboard binding loading and logical-key dispatch.
//!
//! This app-layer module translates winit's logical keys into the encoded
//! Win32 key words imported from `KEYBOARDMD.INI` and saved in `VERA.INI`. It deliberately stops at
//! semantic command names; gameplay effects remain in `input::dispatch`.

use std::collections::BTreeMap;

use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey};

use crate::rules::ini_parser::IniFile;

pub mod catalog;

/// The delegation commands operate an explicitly configured controller.
/// A co-pilot from Get Mods provides its own controls in the match.
pub fn offline_controller_configured() -> bool {
    if !cfg!(any(windows, target_os = "macos", target_os = "linux")) {
        return false;
    }
    let guest = std::env::var_os("VERA20K_COPILOT_WASM").map(std::path::PathBuf::from);
    let bridge = std::env::var_os("VERA20K_BRIDGE_PROGRAM").map(std::path::PathBuf::from);
    match (guest, bridge) {
        (Some(file), None) => file.is_file(),
        (None, Some(file)) => file.is_absolute() && file.is_file(),
        _ => false,
    }
}

pub fn is_controller_command(command: HotkeyCommand) -> bool {
    use HotkeyCommand::*;
    matches!(
        command,
        Copilot | CopilotBeacon | CopilotClearBeacon | CopilotBeaconPriority
            | CopilotPause | CopilotDelegateAll | CopilotDelegateSelected
    )
}

const SHIFT_BIT: u16 = 0x100;
const CTRL_BIT: u16 = 0x200;
const ALT_BIT: u16 = 0x400;
const VK_ESCAPE: u16 = 0x1b;
const VK_SPACE: u16 = 0x20;
const VK_DELETE: u16 = 0x2e;

/// VERA's own commands that come with a key: Performance Stats Ctrl+Alt+F,
/// Thread Stats Ctrl+Alt+G, Lock
/// Cursor to Window Ctrl+Alt+L, Full Screen Alt+Enter, String Keys Ctrl+Alt+K,
/// Edit Layout Ctrl+Alt+E, Super Weapon Building Timers Ctrl+Alt+T, Formation
/// Line F, Formation Lock O, Move Together comma, Ferry J, Guard Zone Ctrl+G,
/// Rotate Primary I, HD art Page Up, Relation Colours Alt+A and Team Colours
/// Alt+T.
/// Retail `KEYBOARDMD.INI` binds none of these keys but F, which is its
/// Follow; [`HotkeyBindings::move_follow_off_formation_key`] moves that.
const VERA_DEFAULT_KEYS: [(HotkeyCommand, u16); 26] = [
    (HotkeyCommand::PerformanceStats, CTRL_BIT | ALT_BIT | 0x46),
    (HotkeyCommand::ThreadStats, CTRL_BIT | ALT_BIT | 0x47),
    (HotkeyCommand::LockCursor, CTRL_BIT | ALT_BIT | 0x4c),
    (HotkeyCommand::FullScreen, ALT_BIT | 0x0d),
    (HotkeyCommand::StringKeys, CTRL_BIT | ALT_BIT | 0x4b),
    (HotkeyCommand::LayoutEdit, CTRL_BIT | ALT_BIT | 0x45),
    (HotkeyCommand::SuperweaponTimers, CTRL_BIT | ALT_BIT | 0x54),
    (HotkeyCommand::ConvenienceHelp, CTRL_BIT | ALT_BIT | 0x48),
    (HotkeyCommand::CheatPanel, CTRL_BIT | ALT_BIT | 0x43),
    (HotkeyCommand::Copilot, CTRL_BIT | ALT_BIT | 0x50),
    (HotkeyCommand::CopilotBeacon, CTRL_BIT | ALT_BIT | 0x42),
    (HotkeyCommand::CopilotClearBeacon, CTRL_BIT | ALT_BIT | 0x4e),
    (HotkeyCommand::CopilotBeaconPriority, CTRL_BIT | ALT_BIT | 0x4a),
    (HotkeyCommand::CopilotPause, CTRL_BIT | ALT_BIT | 0x55),
    (HotkeyCommand::CopilotDelegateAll, CTRL_BIT | ALT_BIT | 0x59),
    (HotkeyCommand::CopilotDelegateSelected, CTRL_BIT | ALT_BIT | 0x4d),
    (HotkeyCommand::FormationLine, FORMATION_LINE_KEY),
    (HotkeyCommand::FormationLock, 0x4f),
    (HotkeyCommand::MoveTogether, 0xbc),
    (HotkeyCommand::Ferry, 0x4a),
    (HotkeyCommand::GuardZone, CTRL_BIT | 0x47),
    (HotkeyCommand::RotatePrimary, 0x49),
    (HotkeyCommand::ToggleHdArt, HD_2D_KEY),
    (HotkeyCommand::RelationColors, ALT_BIT | 0x41),
    // Team Colours sits on Alt+T next to Relation Colours' Alt+A; Ctrl+Alt+T
    // stays Super Weapon Building Timers.
    (HotkeyCommand::TeamColours, ALT_BIT | 0x54),
    // Ctrl+D: the smart-command hotkey (AutoLoad and its extended actions).
    (HotkeyCommand::AutoLoad, CTRL_BIT | 0x44),
];

/// The keys the console pad sends for its chords. Retail binds none of F13–F24,
/// Insert, Pause, Scroll Lock or Num Lock, so each of these means exactly one
/// command whether or not the player has assigned that command a key of his own
/// — which is what a fixed controller layout needs, and why they stay out of
/// the keyboard file and out of Options. Only the console has them: a desktop
/// keyboard's Insert, Pause, Scroll Lock and Num Lock stay the player's to bind.
#[cfg(any(target_os = "horizon", all(test, tests_app_leaf)))]
const PAD_CHORD_KEYS: [(u16, HotkeyCommand); 16] = [
    (0x7c, HotkeyCommand::ToggleSell),
    (0x7d, HotkeyCommand::ToggleRepair),
    (0x7e, HotkeyCommand::ScatterObject),
    (0x7f, HotkeyCommand::GuardObject),
    (0x80, HotkeyCommand::TeamCreate(1)),
    (0x81, HotkeyCommand::TeamCreate(2)),
    (0x82, HotkeyCommand::TeamCreate(3)),
    (0x83, HotkeyCommand::TeamCreate(4)),
    (0x84, HotkeyCommand::TeamSelect(1)),
    (0x85, HotkeyCommand::TeamSelect(2)),
    (0x86, HotkeyCommand::TeamSelect(3)),
    (0x87, HotkeyCommand::TeamSelect(4)),
    // The D-pad: the command bar's buttons 3 to 6, in its own order.
    (0x2d, HotkeyCommand::TypeSelect),   // Insert holds Type Select.
    (0x13, HotkeyCommand::DeployObject), // Pause holds Deploy.
    (0x91, HotkeyCommand::GuardObject),  // Scroll Lock holds Guard.
    (0x90, HotkeyCommand::PlanningMode), // Num Lock holds Planning Mode.
];

#[cfg(any(target_os = "horizon", all(test, tests_app_leaf)))]
fn pad_chord_command(virtual_key: u16) -> Option<HotkeyCommand> {
    PAD_CHORD_KEYS
        .iter()
        .find(|(key, _)| *key == virtual_key)
        .map(|(_, command)| *command)
}
/// F: Formation Line's default key and retail Follow's.
const FORMATION_LINE_KEY: u16 = 0x46;
/// V: where Follow goes when Formation Line takes F. Retail binds nothing to it.
const FOLLOW_MOVED_KEY: u16 = 0x56;
/// Page Up: the HD art key, HD art on and off. Retail binds
/// nothing to it.
const HD_2D_KEY: u16 = 0x21;

fn vera_default_keys() -> impl Iterator<Item = (HotkeyCommand, u16)> {
    VERA_DEFAULT_KEYS.into_iter()
}

fn has_vera_default(command: HotkeyCommand) -> bool {
    vera_default_keys().any(|(owner, _)| owner == command)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyCommand {
    CameraUp,
    CameraDown,
    CameraLeft,
    CameraRight,
    CenterView,
    Options,
    CenterOnRadarEvent,
    TeamSelect(usize),
    TeamAddSelect(usize),
    TeamCreate(usize),
    TeamCenter(usize),
    ToggleAlliance,
    PlaceBeacon,
    AllToCheer,
    DeployObject,
    InfantryTab,
    Follow,
    GuardObject,
    CenterBase,
    ToggleRepair,
    ToggleSell,
    PreviousObject,
    NextObject,
    CombatantSelect,
    StructureTab,
    UnitTab,
    StopObject,
    TypeSelect,
    DefenseTab,
    ScatterObject,
    VeterancyNav,
    HealthNav,
    CursorCheat,
    PlanningMode,
    SidebarDown,
    SidebarUp,
    Delete,
    View(usize),
    Taunt(usize),
    ScreenCapture,
    SetView(usize),
    /// VERA's built-in keys in the `vera20k` keyboard category, each with a
    /// default in [`VERA_DEFAULT_KEYS`]. These five work on every screen
    /// ([`HotkeyBindings::window_command`]).
    PerformanceStats,
    /// Show or hide the performance panel's Threads and Ticks rows.
    ThreadStats,
    LockCursor,
    FullScreen,
    /// Swap the interface between each label's text and its string-table key
    /// while the Developer page's String Keys box is ticked.
    StringKeys,
    /// In a match: turn the layout edit mode on or off, in which the mouse
    /// drags the interface's parts (`input::layout_edit`). It comes with a
    /// default key like the four above but works in a match only.
    LayoutEdit,
    /// In a match: show or hide the Super Weapon Building Timers, every
    /// provider building's own Super countdown above it
    /// (`presentation::ui_overlays`). In the `vera20k` keyboard category with
    /// the Ctrl+Alt+T default.
    SuperweaponTimers,
    /// Held while a left drag draws a formation line, or with Shift a
    /// block (`input::formation_line`). In the `vera20k` keyboard category
    /// with the F default.
    FormationLine,
    /// Lock the selected units' places for later moves, or unlock them
    /// (`input::formation_lock`). In the `vera20k` keyboard category with
    /// the O default.
    FormationLock,
    /// Hold while ordering a move to pace this group together.
    MoveTogether,
    /// In a match: arm the ferry order's drop click for the selected
    /// transports (`input::ferry`). It comes with a default key like the
    /// five above.
    Ferry,
    /// In a match: arm the guard zone click for the selected armed units
    /// (`input::guard_zone`). Ground units defend the zone; aircraft orbit
    /// over it and return to their airfield to reload when out of ammo.
    GuardZone,
    /// In a match: the selected factories of one kind take turns being the
    /// primary (`input::primary_rotation`). It comes with a default key.
    RotatePrimary,
    /// VERA six tabs: the aircraft tab. In the `vera20k` keyboard category
    /// without a default key; R reaches it by cycling (`UnitTab`).
    AircraftTab,
    /// VERA six tabs: the naval tab. In the `vera20k` keyboard category
    /// without a default key; R reaches it by cycling (`UnitTab`).
    NavalTab,
    /// VERA: toggle the convenience help rows (repair/reload countdowns and
    /// more) above friendly buildings and units. Ctrl+Alt+H by default. Saved
    /// in `[VERA] ConvenienceHelp=`. Pure presentation; match only.
    ConvenienceHelp,
    /// VERA: open or close the floating offline Cheat Panel (requires Allow
    /// cheat codes in offline Skirmish or Campaign). Ctrl+Alt+C by default.
    CheatPanel,
    /// Explicit local offline Wasm Copilot delegation toggle.
    Copilot,
    CopilotBeacon,
    CopilotClearBeacon,
    CopilotBeaconPriority,
    CopilotPause,
    CopilotDelegateAll,
    CopilotDelegateSelected,
    /// VERA: toggle "relation colours" — recolour every house by its diplomatic
    /// relation to the local observer (self = blue, ally = green, enemy = red,
    /// neutral unchanged) to tell players apart in large melee matches. Pure
    /// presentation; works in a match only.
    RelationColors,
    /// VERA: turn HD art (`render::hd_switch`, `[VERA] HdArtWithPack=`) on or
    /// off at once, the same setting as the Options list, and save it. Page Up
    /// by default. Pure presentation; match only.
    ToggleHdArt,
    /// VERA: toggle "team colours" — recolour every house by its launch team,
    /// so one team shares one colour on the map and the radar. Alt+T by
    /// default; it turns the relation toggle off and vice versa, since both
    /// write the same override map. Pure presentation; match only.
    TeamColours,
    /// Ctrl+D smart command: context-dependent convenience action on the
    /// selection (transport loading, garrison, engineer, sabotage, etc.).
    /// Registered in the `vera20k` keyboard category with the Ctrl+D default.
    AutoLoad,
    /// Ares 3.0 `FPSCounter`: shows or hides the frame counter at the bottom
    /// left of the battlefield (`app::presentation::ares_tactical_text`).
    /// Listed while Ares plays.
    FpsCounter,
    /// Toggle power in unmodified offline games or where Ares rules allow it.
    /// No default binding. Both routes use the same keyboard command.
    TogglePower,
    /// Phobos: `FireTacticalSW1..10`, positional on the first left-sidebar column.
    FireTacticalSw(usize),
    /// Phobos: collapse/expand the left superweapon sidebar.
    ToggleSwSidebar,
}

/// VERA camera bindings supplement the retail held-arrow fallback at
/// ProcessCommand55DF80. Track the physical source so releasing one alias
/// cannot cancel another held key, and rebinding cannot strand a direction.
#[derive(Debug, Clone, Default)]
pub struct CameraScrollKeys(std::collections::HashMap<KeyCode, KeyCode>);

impl CameraScrollKeys {
    pub fn press(&mut self, physical: KeyCode, direction: KeyCode) {
        self.0.insert(physical, direction);
    }

    pub fn release(&mut self, physical: KeyCode) -> bool {
        self.0.remove(&physical).is_some()
    }

    pub fn held(
        &self,
        keys: &std::collections::HashSet<KeyCode>,
        direction: KeyCode,
    ) -> bool {
        (keys.contains(&direction) && !self.0.contains_key(&direction))
            || self
                .0
                .iter()
                .any(|(physical, arrow)| *arrow == direction && keys.contains(physical))
    }
}

pub fn camera_command_key(resolution: HotkeyResolution) -> Option<KeyCode> {
    match resolution {
        HotkeyResolution::Command(HotkeyCommand::CameraUp) => Some(KeyCode::ArrowUp),
        HotkeyResolution::Command(HotkeyCommand::CameraDown) => Some(KeyCode::ArrowDown),
        HotkeyResolution::Command(HotkeyCommand::CameraLeft) => Some(KeyCode::ArrowLeft),
        HotkeyResolution::Command(HotkeyCommand::CameraRight) => Some(KeyCode::ArrowRight),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyFallback {
    DiplomacyDialog,
    ArrowLeft,
    ArrowUp,
    ArrowRight,
    ArrowDown,
    UnitTabBackward,
    DeleteSelectedBeacon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyResolution {
    Command(HotkeyCommand),
    Fallback(HotkeyFallback),
    Unhandled,
}

impl HotkeyCommand {
    /// Native `CommandClass::AcceptsModifiers`, vtable slot +0x14, consulted by
    /// the FIRST (base virtual-key) lookup in `Process_Command` 0x0055DEE0.
    ///
    /// The shared default body at 0x00535BD0 is `xor al,al; ret 4` — always
    /// false — and 42 of the 47 command vtables point their +0x14 slot at it.
    /// A rejected first lookup falls through to the second lookup keyed on
    /// `key | modifiers`, which for a bare press is the same word, so "default"
    /// is observationally "fires only when no modifier is held".
    ///
    /// Five classes override the slot, and they are why this cannot be one
    /// blanket rule. `TypeSelect` (0x00536880), `CombatantSelect` (0x005367E0),
    /// `VeterancyNav` (0x005369E0) and `HealthNav` (0x00536940) share the body
    /// `mov eax,[esp+4]; shr eax,8; and eax,1; ret 4` — raw bit 8, the Shift
    /// bit, ignoring Ctrl and Alt. `PlanningMode` (0x00536710) is
    /// `mov eax,[esp+4]; test ah,7; ...` — true when any of Shift/Ctrl/Alt is
    /// held. Those five keep firing from their bare-key binding with the
    /// modifier down; the visible one in ordinary play is Shift+T, which stays
    /// a type-select instead of being swallowed.
    ///
    /// Identified by walking the +0x14 data refs to 0x00535BD0 (42 hits, stride
    /// 0x28 = one 9-slot vtable plus its RTTI word), then reading each gap
    /// vtable's +0x04 `GetName` thunk back to its INI-name string. The set is
    /// closed: the grid holds exactly 47 CommandClass vtables, so 42 defaults
    /// plus these 5 account for all of them. `HealthNav` is registered even
    /// though the stock INI leaves it unbound.
    ///
    /// Consequence for VERA's dev chord: Ctrl+Shift+P now resolves to the retail
    /// `CombatantSelect` instead of falling through to the pathgrid overlay
    /// toggle, which keeps its F9 binding.
    fn accepts_base_modifiers(self, modifiers: ModifiersState) -> bool {
        match self {
            Self::TypeSelect | Self::CombatantSelect | Self::VeterancyNav | Self::HealthNav => {
                modifiers.shift_key()
            }
            Self::PlanningMode => modifier_bits(modifiers) != 0,
            // VERA: Shift with the held key makes the drag a block.
            Self::FormationLine => modifier_bits(modifiers) & !SHIFT_BIT == 0,
            _ => modifier_bits(modifiers) == 0,
        }
    }

    /// Exact native vtable +0x14 predicate, also used by assignment at
    /// 48BB40/48BB60. Unlike the dispatch convenience above, the default is false.
    fn accepts_native_modifiers(self, encoded: u16) -> bool {
        match self {
            Self::TypeSelect | Self::CombatantSelect | Self::VeterancyNav | Self::HealthNav => {
                encoded & SHIFT_BIT != 0
            }
            Self::PlanningMode => encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) != 0,
            // VERA: Formation Line takes Shift alone, as above.
            Self::FormationLine => encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) == SHIFT_BIT,
            _ => false,
        }
    }
}

impl HotkeyFallback {
    pub fn arrow_key_code(self) -> Option<winit::keyboard::KeyCode> {
        use winit::keyboard::KeyCode;
        match self {
            Self::ArrowLeft => Some(KeyCode::ArrowLeft),
            Self::ArrowUp => Some(KeyCode::ArrowUp),
            Self::ArrowRight => Some(KeyCode::ArrowRight),
            Self::ArrowDown => Some(KeyCode::ArrowDown),
            Self::DiplomacyDialog | Self::UnitTabBackward | Self::DeleteSelectedBeacon => None,
        }
    }
}

pub fn fallback_scroll_key(
    resolution: HotkeyResolution,
) -> Option<winit::keyboard::KeyCode> {
    match resolution {
        HotkeyResolution::Fallback(fallback) => fallback.arrow_key_code(),
        HotkeyResolution::Command(_) | HotkeyResolution::Unhandled => None,
    }
}

pub fn physical_scroll_key(
    physical: winit::keyboard::KeyCode,
) -> Option<winit::keyboard::KeyCode> {
    use winit::keyboard::KeyCode;
    match physical {
        KeyCode::ArrowLeft | KeyCode::Numpad4 => Some(KeyCode::ArrowLeft),
        KeyCode::ArrowUp | KeyCode::Numpad8 => Some(KeyCode::ArrowUp),
        KeyCode::ArrowRight | KeyCode::Numpad6 => Some(KeyCode::ArrowRight),
        KeyCode::ArrowDown | KeyCode::Numpad2 => Some(KeyCode::ArrowDown),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct HotkeyBindings {
    by_key: BTreeMap<u16, HotkeyCommand>,
    /// VERA commands explicitly unbound (`Name=0`): reloads and startups keep
    /// them unbound instead of restoring their default key.
    vera_cleared: Vec<HotkeyCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingAssignmentError {
    CannotMap,
    CannotRemap,
}

impl HotkeyBindings {
    pub fn from_ini_bytes(bytes: Option<&[u8]>) -> Self {
        let mut bindings = Self::reload_from_ini_bytes(bytes);
        // Startup 532150 calls reload 533D20, then installs these three keys.
        // Cancel/reset use reload alone and must not silently reinstall them.
        bindings.by_key.insert(VK_DELETE, HotkeyCommand::Delete);
        bindings.by_key.insert(VK_ESCAPE, HotkeyCommand::Options);
        bindings
            .by_key
            .insert(VK_SPACE, HotkeyCommand::CenterOnRadarEvent);
        bindings
    }

    pub fn reload_from_ini_bytes(bytes: Option<&[u8]>) -> Self {
        let mut bindings = Self::default();
        if let Some(section) = bytes
            .and_then(|bytes| IniFile::from_bytes(bytes).ok())
            .and_then(|ini| ini.section("Hotkey").cloned())
        {
            for name in section.keys() {
                let Some(command) = command_from_name(name) else {
                    continue;
                };
                // Reload `0x00533D20`: ReadInt over 0 for each entry name.
                let value = section.read_int(name, 0);
                if value == 0 && has_vera_default(command) {
                    if !bindings.vera_cleared.contains(&command) {
                        bindings.vera_cleared.push(command);
                    }
                    continue;
                }
                let Some(encoded) = Some(value)
                    .filter(|value| *value != 0)
                    .and_then(|value| u16::try_from(value).ok())
                else {
                    continue;
                };
                bindings.by_key.insert(encoded, command);
            }
        }
        bindings.move_follow_off_formation_key();
        // A VERA command keeps its default key whenever the profile neither
        // remaps it, explicitly clears it, nor gives the key to another
        // command, and only where Assign could put it. Installing it here,
        // rather than only at startup, also makes Cancel and Reset All show
        // and restore the default.
        for (command, key) in vera_default_keys() {
            if !bindings.vera_cleared.contains(&command)
                && bindings.first_key(command).is_none()
                && !bindings.by_key.contains_key(&key)
                && bindings.assignment_error(command, key).is_none()
            {
                bindings.by_key.insert(key, command);
            }
        }

        bindings
    }

    /// Formation Line's default key is F, which retail `KEYBOARDMD.INI` and
    /// every profile saved from it give to Follow. Where the profile says
    /// nothing about Formation Line and Follow still sits on F, Follow moves
    /// to V (kept on any other key it has, dropped if V is taken) so the
    /// default below can take F. A player who puts Follow back on F unbinds
    /// Formation Line ([`Self::assign`]), which is saved as `FormationLine=0`
    /// and ends this.
    fn move_follow_off_formation_key(&mut self) {
        if self.vera_cleared.contains(&HotkeyCommand::FormationLine)
            || self.first_key(HotkeyCommand::FormationLine).is_some()
            || self.command_at(FORMATION_LINE_KEY) != Some(HotkeyCommand::Follow)
        {
            return;
        }
        self.by_key.remove(&FORMATION_LINE_KEY);
        if self.first_key(HotkeyCommand::Follow).is_none()
            && !self.by_key.contains_key(&FOLLOW_MOVED_KEY)
        {
            self.by_key.insert(FOLLOW_MOVED_KEY, HotkeyCommand::Follow);
        }
    }

    /// The keys claimed by this match. Keep saved controller bindings dormant
    /// while no controller is available, including for module hotkey registration.
    pub fn bound_keys(&self, controller: bool) -> impl Iterator<Item = u16> + '_ {
        self.by_key.iter().filter_map(move |(&key, &command)| {
            (controller || !is_controller_command(command)).then_some(key)
        })
    }

    pub fn command_at(&self, encoded: u16) -> Option<HotkeyCommand> {
        self.by_key.get(&encoded).copied()
    }

    /// The current-shortcut label and replacement both scan ascending keys and
    /// stop at the first match (5FB408..5FB44A and 5FBBAC). Additional bindings survive.
    pub fn first_key(&self, command: HotkeyCommand) -> Option<u16> {
        self.by_key
            .iter()
            .find_map(|(&key, &owner)| (owner == command).then_some(key))
    }

    /// Assign's two modifier rejections (5FBB38..5FBDF1): the command itself
    /// takes the modifiers, or the bare key's owner already takes them.
    fn assignment_error(
        &self,
        command: HotkeyCommand,
        encoded: u16,
    ) -> Option<BindingAssignmentError> {
        if encoded & (SHIFT_BIT | CTRL_BIT | ALT_BIT) == 0 {
            return None;
        }
        if command.accepts_native_modifiers(encoded) {
            return Some(BindingAssignmentError::CannotMap);
        }
        self.command_at(encoded & 0xff)
            .is_some_and(|owner| owner.accepts_native_modifiers(encoded))
            .then_some(BindingAssignmentError::CannotRemap)
    }

    /// Original 5FBB38..5FBDF1; executable comparisons in keyboard_bindings.json.
    /// Zero unassigns the first existing shortcut. Rejections leave all bindings intact.
    pub fn assign(
        &mut self,
        command: HotkeyCommand,
        encoded: u16,
    ) -> Result<(), BindingAssignmentError> {
        if let Some(error) = self.assignment_error(command, encoded) {
            return Err(error);
        }
        if has_vera_default(command) {
            self.vera_cleared.retain(|&owner| owner != command);
            if encoded == 0 {
                self.vera_cleared.push(command);
            }
        }
        if let Some(key) = self.first_key(command) {
            self.by_key.remove(&key);
        }
        if encoded != 0
            && let Some(displaced) = self.by_key.insert(encoded, command)
            && displaced != command
            && has_vera_default(displaced)
            && self.first_key(displaced).is_none()
            && !self.vera_cleared.contains(&displaced)
        {
            // Taking a VERA command's last key unbinds it for good, as an
            // explicit unbind does; otherwise its default would come back
            // the moment the key is free again.
            self.vera_cleared.push(displaced);
        }
        Ok(())
    }

    /// Back's fresh INI writer (5FB900..5FB9D8) visits ascending encoded keys.
    /// Repeated command names overwrite their earlier value, retaining the
    /// first insertion position. Thus the highest key survives disk round-trip.
    pub fn to_ini_string(&self) -> String {
        use std::fmt::Write;
        let mut entries: Vec<(&str, u16)> = Vec::new();
        for (&key, &command) in &self.by_key {
            let Some(metadata) = catalog::registered_commands()
                .iter()
                .find(|row| row.command == command)
            else {
                continue;
            };
            if let Some((_, value)) = entries
                .iter_mut()
                .find(|(name, _)| *name == metadata.ini_name)
            {
                *value = key;
            } else {
                entries.push((metadata.ini_name, key));
            }
        }
        // An explicit zero keeps a deliberate unbind through reloads and the
        // next startup; an absent row would restore the default.
        for command in &self.vera_cleared {
            if let Some(metadata) = catalog::registered_commands()
                .iter()
                .find(|row| row.command == *command)
            {
                entries.push((metadata.ini_name, 0));
            }
        }
        let mut output = String::from("[Hotkey]\n");
        for (name, key) in entries {
            writeln!(output, "{name}={key}").expect("writing a String cannot fail");
        }
        output
    }

    pub fn resolve_event(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> HotkeyResolution {
        self.resolve_play_event(logical_key, location, modifiers, true)
    }

    pub fn resolve_play_event(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
        controller: bool,
    ) -> HotkeyResolution {
        let lookup = |key| {
            self.command_at(key)
                .filter(|&command| controller || !is_controller_command(command))
        };
        // Native removes the 0x800 release bit from both lookup identities and
        // passes the raw edge only to CanExecute; ordinary receivers reject
        // releases. The app therefore resolves one edge-neutral identity and
        // models press/release only for the hardcoded held-arrow fallback.
        let Some(virtual_key) = logical_virtual_key(logical_key, location) else {
            return HotkeyResolution::Unhandled;
        };
        // The console pad's own keys answer before the profile's bindings: they
        // are not part of the keyboard file, and a held shoulder must not turn
        // a chord into something else.
        #[cfg(target_os = "horizon")]
        if let Some(command) = pad_chord_command(virtual_key) {
            return HotkeyResolution::Command(command);
        }
        if let Some(command) = lookup(virtual_key)
            && command.accepts_base_modifiers(modifiers)
        {
            return HotkeyResolution::Command(command);
        }
        if let Some(command) = lookup(virtual_key | modifier_bits(modifiers)) {
            return HotkeyResolution::Command(command);
        }
        // A block drag already holds Shift. Respect an explicit chord first.
        if modifier_bits(modifiers) == SHIFT_BIT
            && self.by_key.get(&virtual_key) == Some(&HotkeyCommand::MoveTogether)
        {
            return HotkeyResolution::Command(HotkeyCommand::MoveTogether);
        }
        // VERA six tabs: Shift with UnitTab's key, when Shift+key is bound to
        // nothing, steps the unit tabs backwards (dispatch drops it without
        // the six tabs). Using a distinct fallback keeps an explicit Shift+<key>
        // binding on `UnitTab` working normally in 4-tab and 6-tab modes.
        if modifier_bits(modifiers) == SHIFT_BIT
            && self.by_key.get(&virtual_key) == Some(&HotkeyCommand::UnitTab)
        {
            return HotkeyResolution::Fallback(HotkeyFallback::UnitTabBackward);
        }
        // ProcessCommand55E079 opens Options only after both binding lookups
        // fail, including when A3 reload533D20 has removed the startup binding.
        if virtual_key == VK_ESCAPE {
            return HotkeyResolution::Command(HotkeyCommand::Options);
        }
        fallback_for_virtual_key(virtual_key)
            .map(HotkeyResolution::Fallback)
            .unwrap_or(HotkeyResolution::Unhandled)
    }

    /// VERA's every-screen commands (Performance Stats, Thread Stats, Lock
    /// Cursor to Window, Full Screen, String Keys), which the window owner runs before any
    /// screen's own keys. A binding on a key that types text, held without Ctrl
    /// or Alt, is left to the battle's hotkey dispatch, which serves the chat
    /// edit first, so text boxes keep their letters.
    pub fn window_command(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> Option<HotkeyCommand> {
        let HotkeyResolution::Command(
            command @ (HotkeyCommand::PerformanceStats
            | HotkeyCommand::ThreadStats
            | HotkeyCommand::LockCursor
            | HotkeyCommand::FullScreen
            | HotkeyCommand::StringKeys),
        ) = self.resolve_event(logical_key, location, modifiers)
        else {
            return None;
        };
        let chord = modifier_bits(modifiers) & (CTRL_BIT | ALT_BIT) != 0;
        let typing = logical_virtual_key(logical_key, location).is_some_and(types_text);
        (chord || !typing).then_some(command)
    }

    #[cfg(test)]
    fn resolve(
        &self,
        logical_key: &Key,
        location: KeyLocation,
        modifiers: ModifiersState,
    ) -> Option<HotkeyCommand> {
        match self.resolve_event(logical_key, location, modifiers) {
            HotkeyResolution::Command(command) => Some(command),
            HotkeyResolution::Fallback(_) | HotkeyResolution::Unhandled => None,
        }
    }
}

/// Keys that type a character into a text box: Space, the digits and
/// letters, the keypad's digits and operators and the OEM punctuation keys.
fn types_text(virtual_key: u16) -> bool {
    matches!(
        virtual_key,
        0x20 | 0x30..=0x39 | 0x41..=0x5a | 0x60..=0x6f | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2
    )
}

fn fallback_for_virtual_key(virtual_key: u16) -> Option<HotkeyFallback> {
    Some(match virtual_key {
        0x09 => HotkeyFallback::DiplomacyDialog,
        0x25 => HotkeyFallback::ArrowLeft,
        0x26 => HotkeyFallback::ArrowUp,
        0x27 => HotkeyFallback::ArrowRight,
        0x28 => HotkeyFallback::ArrowDown,
        _ => return None,
    })
}

/// The four modifiers the game reads, as a key edge names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModifierKind {
    Shift,
    Control,
    Alt,
    Super,
}

/// A non-modifier key the layout maps to a modifier.
///
/// Keyed by the physical code: one code can be held once, while another code
/// may map to the same modifier at the same time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RemappedModifier {
    code: KeyCode,
    kind: ModifierKind,
}

/// The modifier keys currently held, one flag per side, plus the non-modifier
/// keys the layout maps to a modifier.
///
/// Modifier state is derived from the key press/release edges and never from
/// `WindowEvent::ModifiersChanged`. winit re-derives that event from the
/// modifier flags of every mouse event, and on macOS the mouse events
/// delivered while the built-in keyboard holds Control carry no Control flag:
/// the trace of 2026-10-08 shows `ControlLeft Pressed`, `CONTROL`, then an
/// empty modifier set before the first click, which turned every Ctrl+click
/// into a plain Move. An external keyboard's Ctrl did not drop. Tracking the
/// edges makes the game's view of Ctrl/Shift/Alt independent of what the
/// platform attaches to mouse events; a release that never arrives (Alt+Tab)
/// is already covered by the focus-edge reset.
///
/// An edge carries both the physical key and its logical identity (issue
/// #5380). A key the layout remaps to a modifier — Caps Lock under XKB's
/// `ctrl:nocaps`, or a key a layout maps to Control — keeps its non-modifier
/// code, and Wayland sends the raw hardware code whatever the compositor
/// remapped, so only the logical identity says the key is Control now. Such a
/// key sets the modifier's side-agnostic bit, which stands beside the sides so
/// that a physical Control held at the same time keeps Control down. A key
/// whose code is the modifier keeps its side even when its logical identity is
/// not one: AltRight reports AltGraph on some European layouts.
///
/// Remapped keys are tracked per physical code rather than as one bit, so two
/// layout keys mapped to the same modifier release independently.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldModifierKeys {
    bits: u16,
    remapped: Vec<RemappedModifier>,
}

impl HeldModifierKeys {
    const LSHIFT: u16 = 1 << 0;
    const RSHIFT: u16 = 1 << 1;
    const LCONTROL: u16 = 1 << 2;
    const RCONTROL: u16 = 1 << 3;
    const LALT: u16 = 1 << 4;
    const RALT: u16 = 1 << 5;
    const LSUPER: u16 = 1 << 6;
    const RSUPER: u16 = 1 << 7;

    /// The kind and side bit of a physical modifier code.
    fn physical(code: KeyCode) -> Option<(ModifierKind, u16)> {
        use ModifierKind::{Alt, Control, Shift, Super};
        Some(match code {
            KeyCode::ShiftLeft => (Shift, Self::LSHIFT),
            KeyCode::ShiftRight => (Shift, Self::RSHIFT),
            KeyCode::ControlLeft => (Control, Self::LCONTROL),
            KeyCode::ControlRight => (Control, Self::RCONTROL),
            KeyCode::AltLeft => (Alt, Self::LALT),
            KeyCode::AltRight => (Alt, Self::RALT),
            KeyCode::SuperLeft => (Super, Self::LSUPER),
            KeyCode::SuperRight => (Super, Self::RSUPER),
            _ => return None,
        })
    }

    /// The modifier a logical key names, when it names one.
    fn logical(key: &Key) -> Option<ModifierKind> {
        match key {
            Key::Named(NamedKey::Shift) => Some(ModifierKind::Shift),
            Key::Named(NamedKey::Control) => Some(ModifierKind::Control),
            Key::Named(NamedKey::Alt) => Some(ModifierKind::Alt),
            Key::Named(NamedKey::Super | NamedKey::Meta) => Some(ModifierKind::Super),
            _ => None,
        }
    }

    /// Remember a key the layout maps to a modifier, one entry per held code.
    fn remember_remapped(&mut self, code: KeyCode, kind: ModifierKind) {
        if let Some(entry) = self.remapped.iter_mut().find(|entry| entry.code == code) {
            entry.kind = kind;
        } else {
            self.remapped.push(RemappedModifier { code, kind });
        }
    }

    /// Apply one key edge. Returns false when the edge is not a modifier.
    fn record(&mut self, code: KeyCode, logical: Option<&Key>, pressed: bool) -> bool {
        // A release must remove the key that was held, even if the layout
        // names it differently now.
        if !pressed && let Some(index) = self.remapped.iter().position(|entry| entry.code == code) {
            self.remapped.remove(index);
            return true;
        }
        let named = logical.and_then(Self::logical);
        if let Some((kind, bit)) = Self::physical(code) {
            if !pressed {
                self.bits &= !bit;
                return true;
            }
            if let Some(named) = named.filter(|&named| named != kind) {
                self.remember_remapped(code, named);
            } else {
                self.bits |= bit;
            }
            return true;
        }
        let Some(named) = named else {
            return false;
        };
        if pressed {
            self.remember_remapped(code, named);
        }
        // A non-modifier release that was never recorded changes nothing.
        pressed
    }

    pub fn clear(&mut self) {
        self.bits = 0;
        self.remapped.clear();
    }

    /// The modifier set the held keys produce: physical sides plus the layout
    /// keys that name a modifier.
    pub fn state(&self) -> ModifiersState {
        let remapped = |kind| self.remapped.iter().any(|entry| entry.kind == kind);
        let mut state = ModifiersState::empty();
        state.set(
            ModifiersState::SHIFT,
            self.bits & (Self::LSHIFT | Self::RSHIFT) != 0 || remapped(ModifierKind::Shift),
        );
        state.set(
            ModifiersState::CONTROL,
            self.bits & (Self::LCONTROL | Self::RCONTROL) != 0 || remapped(ModifierKind::Control),
        );
        state.set(
            ModifiersState::ALT,
            self.bits & (Self::LALT | Self::RALT) != 0 || remapped(ModifierKind::Alt),
        );
        state.set(
            ModifiersState::SUPER,
            self.bits & (Self::LSUPER | Self::RSUPER) != 0 || remapped(ModifierKind::Super),
        );
        state
    }
}

/// Record one keyboard edge into the held modifier keys and refresh the two
/// modifier views. Returns false, changing nothing, when the key is not a
/// modifier.
///
/// Shell controls observe the live message pump while gameplay retains its
/// paused admission snapshot. A3 capture must not latch a modifier into gameplay
/// when its key-up occurs later in the paused parent.
///
/// `logical` is the edge's logical key, which is how a key the layout remaps to
/// a modifier is seen (see [`HeldModifierKeys`]); a synthetic edge passes
/// `None`.
pub fn record_modifier_key(
    held: &mut HeldModifierKeys,
    live: &mut ModifiersState,
    gameplay: &mut ModifiersState,
    code: KeyCode,
    logical: Option<&Key>,
    pressed: bool,
    paused: bool,
) -> bool {
    if !held.record(code, logical, pressed) {
        return false;
    }
    *live = held.state();
    if !paused {
        *gameplay = *live;
    }
    true
}

pub fn modifier_bits(modifiers: ModifiersState) -> u16 {
    (if modifiers.shift_key() { SHIFT_BIT } else { 0 })
        | (if modifiers.control_key() { CTRL_BIT } else { 0 })
        | (if modifiers.alt_key() { ALT_BIT } else { 0 })
}

pub fn input_admitted_while_paused(paused: bool, key: &Key) -> bool {
    !paused || matches!(key, Key::Named(NamedKey::Escape))
}

/// Windows derives `key_without_modifiers` with NumLock forced off. Preserve
/// the raw logical keypad identity, while standard keys use the modifier-free
/// value needed for bindings such as Shift+1.
pub fn binding_logical_key<'a>(
    raw: &'a Key,
    without_modifiers: &'a Key,
    location: KeyLocation,
) -> &'a Key {
    if location == KeyLocation::Numpad {
        raw
    } else {
        without_modifiers
    }
}

pub fn logical_virtual_key(key: &Key, location: KeyLocation) -> Option<u16> {
    match key {
        Key::Character(text) if text.chars().count() == 1 => {
            let character = text.chars().next()?.to_ascii_uppercase();
            if location == KeyLocation::Numpad {
                if character.is_ascii_digit() {
                    return Some(0x60 + (character as u16 - '0' as u16));
                }
                match character {
                    '.' | ',' => return Some(0x6e),
                    '*' => return Some(0x6a),
                    '+' => return Some(0x6b),
                    '-' => return Some(0x6d),
                    '/' => return Some(0x6f),
                    _ => {}
                }
            }
            if character.is_ascii_alphanumeric() {
                Some(character as u16)
            } else {
                printable_virtual_key(character)
            }
        }
        Key::Named(named) => named_virtual_key(*named),
        _ => None,
    }
}

/// Native receives a Win32 virtual key before 55DEE0 dispatch. Winit supplies
/// the modifier-free logical character instead, so OEM punctuation and ordinary
/// national-layout letters must be mapped through the current Windows layout.
/// VkKeyScanW's high-byte modifier recipe is not an event modifier state; the
/// caller already owns the actual Shift/Ctrl/Alt bits.
#[cfg(windows)]
fn printable_virtual_key(character: char) -> Option<u16> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn VkKeyScanW(character: u16) -> i16;
    }
    let character = u16::try_from(character as u32).ok()?;
    // SAFETY: VkKeyScanW takes one UTF-16 code unit and no pointers.
    let encoded = unsafe { VkKeyScanW(character) };
    (encoded != -1).then_some(encoded as u16 & 0xff)
}

#[cfg(not(windows))]
const PORTABLE_OEM_KEYS: [(char, u16); 11] = [
    (';', 0xba),
    ('=', 0xbb),
    (',', 0xbc),
    ('-', 0xbd),
    ('.', 0xbe),
    ('/', 0xbf),
    ('`', 0xc0),
    ('[', 0xdb),
    ('\\', 0xdc),
    (']', 0xdd),
    ('\'', 0xde),
];

/// Non-Windows keyboards have no Win32 layout lookup. Use the conventional
/// US OEM identities for portable punctuation bindings; Windows retains its
/// layout-specific VkKeyScanW above. Imported non-US Windows OEM bindings may
/// need rebinding on these hosts. See Win32's layout-dependent OEM definitions:
/// https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes
#[cfg(not(windows))]
fn printable_virtual_key(character: char) -> Option<u16> {
    PORTABLE_OEM_KEYS
        .iter()
        .find_map(|&(text, vk)| (text == character).then_some(vk))
}

#[cfg(not(windows))]
pub fn portable_oem_key_name(vk: u16) -> Option<char> {
    PORTABLE_OEM_KEYS
        .iter()
        .find_map(|&(text, key)| (key == vk).then_some(text))
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn MapVirtualKeyW(code: u32, map_type: u32) -> u32;
    fn GetKeyNameTextW(parameter: i32, buffer: *mut u16, size: i32) -> i32;
}

fn virtual_key_name(vk: u16) -> String {
    #[cfg(windows)]
    {
        let mut buffer = [0u16; 32];
        // SAFETY: read-only platform lookup, valid fixed UTF16 buffer and size.
        let length = unsafe {
            let scan = MapVirtualKeyW(u32::from(vk), 0);
            GetKeyNameTextW(((scan << 16) | 0x02000001) as i32, buffer.as_mut_ptr(), 32)
        };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
    }
    // VERA: Windows names its keys in its own language; elsewhere VERA's
    // language files name them.
    #[cfg(not(windows))]
    {
        use crate::i18n::tr;
        match vk {
            0 => String::new(),
            0x0d => tr("VERA:KeyEnter"),
            16 => tr("VERA:KeyShift"),
            17 => tr("VERA:KeyCtrl"),
            18 => tr("VERA:KeyAlt"),
            0x13 => tr("VERA:KeyPause"),
            0x14 => tr("VERA:KeyCapsLock"),
            0x1b => tr("VERA:KeyEsc"),
            0x20 => tr("VERA:KeySpace"),
            0x2c => tr("VERA:KeyPrintScreen"),
            0x90 => tr("VERA:KeyNumLock"),
            0x30..=0x5a => char::from_u32(u32::from(vk)).unwrap().to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x6f),
            _ => portable_oem_key_name(vk)
                .map_or_else(|| format!("{vk}"), |text| text.to_string()),
        }
    }
}

/// Original61EF70: Alt,Ctrl,Shift names joined by literal '+', then low-byteVK.
/// No CSF 'None' placeholder; an empty native key name produces an empty caption.
pub fn key_name(encoded: u16) -> String {
    let mut output = String::new();
    for (mask, vk) in [(0x400, 18), (0x200, 17), (0x100, 16)] {
        if encoded & mask != 0 {
            output.push_str(&virtual_key_name(vk));
            output.push('+');
        }
    }
    output.push_str(&virtual_key_name(encoded & 0xff));
    output
}

fn named_virtual_key(key: NamedKey) -> Option<u16> {
    Some(match key {
        NamedKey::Backspace => 0x08,
        NamedKey::Tab => 0x09,
        NamedKey::Clear => 0x0c,
        NamedKey::Enter => 0x0d,
        NamedKey::Shift => 0x10,
        NamedKey::Control => 0x11,
        NamedKey::Alt => 0x12,
        NamedKey::Pause => 0x13,
        NamedKey::CapsLock => 0x14,
        NamedKey::Escape => VK_ESCAPE,
        NamedKey::Space => VK_SPACE,
        NamedKey::PageUp => 0x21,
        NamedKey::PageDown => 0x22,
        NamedKey::End => 0x23,
        NamedKey::Home => 0x24,
        NamedKey::ArrowLeft => 0x25,
        NamedKey::ArrowUp => 0x26,
        NamedKey::ArrowRight => 0x27,
        NamedKey::ArrowDown => 0x28,
        NamedKey::PrintScreen => 0x2c,
        NamedKey::Insert => 0x2d,
        NamedKey::Delete => VK_DELETE,
        NamedKey::F1 => 0x70,
        NamedKey::F2 => 0x71,
        NamedKey::F3 => 0x72,
        NamedKey::F4 => 0x73,
        NamedKey::F5 => 0x74,
        NamedKey::F6 => 0x75,
        NamedKey::F7 => 0x76,
        NamedKey::F8 => 0x77,
        NamedKey::F9 => 0x78,
        NamedKey::F10 => 0x79,
        NamedKey::F11 => 0x7a,
        NamedKey::F12 => 0x7b,
        NamedKey::F13 => 0x7c,
        NamedKey::F14 => 0x7d,
        NamedKey::F15 => 0x7e,
        NamedKey::F16 => 0x7f,
        NamedKey::F17 => 0x80,
        NamedKey::F18 => 0x81,
        NamedKey::F19 => 0x82,
        NamedKey::F20 => 0x83,
        NamedKey::F21 => 0x84,
        NamedKey::F22 => 0x85,
        NamedKey::F23 => 0x86,
        NamedKey::F24 => 0x87,
        NamedKey::NumLock => 0x90,
        // The D-pad's Guard: retail binds Scroll Lock to nothing, and no
        // other key here can carry it.
        #[cfg(target_os = "horizon")]
        NamedKey::ScrollLock => 0x91,
        _ => return None,
    })
}

/// A registered command by its keyboard-file name, without regard to
/// capitals: what a layout file's `Command=` names. The keyboard file itself
/// compares exact bytes ([`command_from_name`]).
pub fn command_named(name: &str) -> Option<HotkeyCommand> {
    catalog::registered_commands()
        .iter()
        .find(|row| row.ini_name.eq_ignore_ascii_case(name))
        .map(|row| row.command)
}

fn command_from_name(name: &str) -> Option<HotkeyCommand> {
    // Reload 533DE4..533E29 walks registered vtable+4 names and compares exact
    // bytes. Numbered commands are registered names, not a permissive grammar.
    catalog::registered_commands()
        .iter()
        .find(|row| row.ini_name == name)
        .map(|row| row.command)
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn cheat_panel_shortcut_works_with_or_without_a_controller_module() {
        let bindings = HotkeyBindings::from_ini_bytes(None);
        let location = KeyLocation::Standard;
        let plain = character("c");
        let modified = character("ç");
        let key = binding_logical_key(&modified, &plain, location);
        for controller in [false, true] {
            assert_eq!(
                bindings.resolve_play_event(
                    key,
                    location,
                    ModifiersState::CONTROL | ModifiersState::ALT,
                    controller,
                ),
                HotkeyResolution::Command(HotkeyCommand::CheatPanel)
            );
        }
    }

    #[test]
    fn copilot_shortcuts_yield_to_client_modules_without_losing_saved_keys() {
        let bindings = HotkeyBindings::from_ini_bytes(None);
        let key = CTRL_BIT | ALT_BIT | 0x50;
        let resolve = |controller| bindings.resolve_play_event(
            &Key::Character("p".into()),
            KeyLocation::Standard,
            ModifiersState::CONTROL | ModifiersState::ALT,
            controller,
        );
        assert!(!bindings.bound_keys(false).any(|k| k == key));
        assert_eq!(resolve(false), HotkeyResolution::Unhandled);
        assert!(bindings.bound_keys(true).any(|k| k == key));
        assert_eq!(resolve(true), HotkeyResolution::Command(HotkeyCommand::Copilot));
        assert_eq!(bindings.first_key(HotkeyCommand::Copilot), Some(key));
    }

    #[test]
    fn copilot_hotkey_default_is_explicit_and_registered() {
        let bindings = HotkeyBindings::from_ini_bytes(None);
        assert_eq!(bindings.first_key(HotkeyCommand::Copilot), Some(CTRL_BIT | ALT_BIT | 0x50));
        assert_eq!(bindings.command_at(CTRL_BIT | ALT_BIT | 0x50), Some(HotkeyCommand::Copilot));
        for (command,key) in [(HotkeyCommand::CopilotBeacon,0x42),(HotkeyCommand::CopilotClearBeacon,0x4e),
            (HotkeyCommand::CopilotBeaconPriority,0x4a),(HotkeyCommand::CopilotPause,0x55),
            (HotkeyCommand::CopilotDelegateAll,0x59),(HotkeyCommand::CopilotDelegateSelected,0x4d)] {
            assert_eq!(bindings.first_key(command),Some(CTRL_BIT|ALT_BIT|key));
            assert_eq!(bindings.command_at(CTRL_BIT|ALT_BIT|key),Some(command));
        }
    }

    #[test]
    fn move_together_has_a_separate_remappable_key() {
        let key = HotkeyCommand::MoveTogether;
        let defaults = HotkeyBindings::from_ini_bytes(None);
        assert_eq!(defaults.command_at(0xbc), Some(key));
        assert_eq!(
            defaults.command_at(0x4f),
            Some(HotkeyCommand::FormationLock)
        );
        let own = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nMoveTogether=190\n"));
        assert_eq!(own.first_key(key), Some(190));
        assert_ne!(own.command_at(0xbc), Some(key));
        let off = HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nMoveTogether=0\n"));
        assert_eq!(off.first_key(key), None);
    }

    #[test]
    fn move_together_accepts_block_drag_shift_unless_the_chord_is_bound() {
        let mut keys = HotkeyBindings::from_ini_bytes(None);
        let resolve = |keys: &HotkeyBindings| {
            keys.resolve_event(
                &character(","),
                KeyLocation::Standard,
                ModifiersState::SHIFT,
            )
        };
        assert_eq!(
            resolve(&keys),
            HotkeyResolution::Command(HotkeyCommand::MoveTogether)
        );
        keys.assign(HotkeyCommand::StopObject, 0xbc | SHIFT_BIT)
            .unwrap();
        assert_eq!(
            resolve(&keys),
            HotkeyResolution::Command(HotkeyCommand::StopObject)
        );
    }

    fn native_keyboard_fixture() -> &'static serde_json::Value {
        crate::test_fixture::json("tools/storage_oracle/keyboard_bindings.json")
    }

    #[test]
    fn registered_catalog_matches_original_objects_and_metadata_getters() {
        let fixture = native_keyboard_fixture();
        let native: Vec<_> = fixture["catalog"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["ini_name"] != "PageUser")
            .collect();
        let catalog = catalog::retail_commands();
        assert_eq!(catalog.len(), 86);
        assert_eq!(catalog.len(), native.len());
        for (index, (actual, expected)) in catalog.iter().zip(native).enumerate() {
            assert_eq!(actual.ini_name, expected["ini_name"].as_str().unwrap());
            assert_eq!(actual.name_key, expected["name_key"].as_str().unwrap());
            assert_eq!(
                actual.category_key,
                expected["category_key"].as_str().unwrap()
            );
            assert_eq!(
                actual.description_key,
                expected["description_key"].as_str().unwrap()
            );
            assert_eq!(
                actual.parameter.map(u64::from),
                expected["parameter"].as_u64()
            );
            assert_eq!(command_from_name(actual.ini_name), Some(actual.command));
            assert!(
                !catalog[..index]
                    .iter()
                    .any(|row| row.command == actual.command)
            );
        }
    }

    /// Team Colours sits on Alt+T and leaves Ctrl+Alt+T (Super Weapon Building
    /// Timers) alone; it rebinds and clears like every VERA key.

    #[test]
    fn keypad_decimal_and_operators_keep_their_win32_identities() {
        for (text, expected) in [
            (".", 110),
            (",", 110),
            ("*", 106),
            ("+", 107),
            ("-", 109),
            ("/", 111),
        ] {
            let mut bindings = HotkeyBindings::default();
            bindings
                .assign(HotkeyCommand::StopObject, expected)
                .unwrap();
            assert_eq!(
                logical_virtual_key(&character(text), KeyLocation::Numpad),
                Some(expected)
            );
            assert_eq!(
                bindings.resolve(
                    &character(text),
                    KeyLocation::Numpad,
                    ModifiersState::empty()
                ),
                Some(HotkeyCommand::StopObject)
            );
        }
        // NumLock-off Delete is VK_DELETE even on the keypad; it is not VK_DECIMAL.
        for location in [KeyLocation::Standard, KeyLocation::Numpad] {
            assert_eq!(
                logical_virtual_key(&Key::Named(NamedKey::Delete), location),
                Some(46)
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn ordinary_oem_bindings_dispatch_using_preserved_host_keyboard_mapping() {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetKeyboardLayoutNameW(name: *mut u16) -> i32;
        }
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/keyboard_key_names.json",
        ))
        .unwrap();
        let mut layout = [0u16; 9];
        // SAFETY: Windows writes at most KL_NAMELENGTH (9) UTF-16 units.
        assert_ne!(unsafe { GetKeyboardLayoutNameW(layout.as_mut_ptr()) }, 0);
        let current = String::from_utf16_lossy(&layout[..8]);
        if fixture["host"]["keyboard_layout"].as_str() != Some(current.as_str()) {
            // Fixture coverage is explicitly the captured host layout, not every layout.
            return;
        }
        let mut checked = 0;
        for row in fixture["printable"].as_array().unwrap() {
            let mapping = row["mapping"].as_i64().unwrap();
            if !(0..=255).contains(&mapping) {
                continue; // Only ordinary unmodified characters in this bounded probe.
            }
            let key = character(row["character"].as_str().unwrap());
            let mut bindings = HotkeyBindings::default();
            bindings
                .assign(HotkeyCommand::StopObject, mapping as u16 | CTRL_BIT)
                .unwrap();
            assert_eq!(
                bindings.resolve(&key, KeyLocation::Standard, ModifiersState::CONTROL),
                Some(HotkeyCommand::StopObject),
                "{}",
                row["character"]
            );
            assert_eq!(
                bindings.resolve(&key, KeyLocation::Standard, ModifiersState::empty()),
                None
            );
            checked += 1;
        }
        assert!(checked >= 5);
    }

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    /// Shift with UnitTab's key steps the six tabs backwards only while
    /// Shift+key is free: a player's own Shift+R keeps its command.
    #[test]
    fn shift_with_the_unit_tab_key_yields_to_its_own_binding() {
        let (r, shift) = (character("r"), ModifiersState::SHIFT);
        let mut bindings = HotkeyBindings::default();
        bindings.assign(HotkeyCommand::UnitTab, 0x52).unwrap();
        assert_eq!(
            bindings.resolve_event(&r, KeyLocation::Standard, shift),
            HotkeyResolution::Fallback(HotkeyFallback::UnitTabBackward)
        );
        bindings
            .assign(HotkeyCommand::StopObject, 0x52 | SHIFT_BIT)
            .unwrap();
        assert_eq!(
            bindings.resolve_event(&r, KeyLocation::Standard, shift),
            HotkeyResolution::Command(HotkeyCommand::StopObject)
        );
        // Rebinding UnitTab itself to a Shift-modified chord resolves directly
        // as Command(UnitTab) so stock 4-tab mode still honors it.
        bindings
            .assign(HotkeyCommand::UnitTab, 0x52 | SHIFT_BIT)
            .unwrap();
        assert_eq!(
            bindings.resolve_event(&r, KeyLocation::Standard, shift),
            HotkeyResolution::Command(HotkeyCommand::UnitTab)
        );
    }

    /// Ares' CommandClassCallback_Register (hook `0x533058`) registers
    /// FPSCounter, then TogglePower, where gamemd allocates UnitTab, with no
    /// default key.
    #[test]
    fn ares_commands_register_before_unit_tab_without_a_key() {
        let catalog = catalog::registered_commands();
        let at = catalog
            .iter()
            .position(|row| row.ini_name == "TogglePower")
            .expect("TogglePower is registered");
        assert_eq!(catalog[at + 1].command, HotkeyCommand::UnitTab);
        assert_eq!(catalog[at - 1].command, HotkeyCommand::FpsCounter);
        assert_eq!(catalog[at - 1].ini_name, "FPSCounter");
        assert_eq!(catalog[at - 1].category_key, "TXT_DEVELOPMENT");
        assert_eq!(catalog[at].name_key, "TXT_TOGGLE_POWER");
        assert_eq!(catalog[at].category_key, "TXT_INTERFACE");
        assert_eq!(
            HotkeyBindings::from_ini_bytes(Some(b"[Hotkey]\nTogglePower=80\n"))
                .first_key(HotkeyCommand::TogglePower),
            Some(80)
        );
        assert_eq!(
            HotkeyBindings::from_ini_bytes(None).first_key(HotkeyCommand::TogglePower),
            None
        );
    }

    #[test]
    fn paused_capture_admits_only_escape() {
        assert!(input_admitted_while_paused(
            true,
            &Key::Named(NamedKey::Escape)
        ));
        assert!(!input_admitted_while_paused(true, &character("s")));
        assert!(input_admitted_while_paused(false, &character("s")));
    }

    #[test]
    fn held_scroll_keys_canonicalize_keypad_fallbacks_and_preserve_binding_precedence() {
        use winit::keyboard::KeyCode;

        assert_eq!(
            fallback_scroll_key(HotkeyResolution::Fallback(HotkeyFallback::ArrowDown)),
            Some(KeyCode::ArrowDown)
        );
        assert_eq!(
            fallback_scroll_key(HotkeyResolution::Command(HotkeyCommand::SidebarDown)),
            None
        );
        assert_eq!(
            physical_scroll_key(KeyCode::Numpad2),
            Some(KeyCode::ArrowDown)
        );
        assert_eq!(
            physical_scroll_key(KeyCode::ArrowLeft),
            Some(KeyCode::ArrowLeft)
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn portable_oem_shortcuts_roundtrip_saved_bindings() {
        // Win32's US OEM identities. Windows keeps its real layout lookup;
        // non-Windows hosts must at least be able to bind ordinary punctuation.
        for (text, vk) in [
            (";", 0xba),
            ("=", 0xbb),
            (",", 0xbc),
            ("-", 0xbd),
            (".", 0xbe),
            ("/", 0xbf),
            ("`", 0xc0),
            ("[", 0xdb),
            ("\\", 0xdc),
            ("]", 0xdd),
            ("'", 0xde),
        ] {
            let key = character(text);
            assert_eq!(logical_virtual_key(&key, KeyLocation::Standard), Some(vk));
            let mut bindings = HotkeyBindings::default();
            bindings
                .assign(HotkeyCommand::StopObject, vk | CTRL_BIT)
                .unwrap();
            let saved = bindings.to_ini_string();
            let bindings = HotkeyBindings::reload_from_ini_bytes(Some(saved.as_bytes()));
            assert_eq!(
                bindings.resolve_event(&key, KeyLocation::Standard, ModifiersState::CONTROL),
                HotkeyResolution::Command(HotkeyCommand::StopObject),
                "{text}"
            );
        }
    }

    #[test]
    fn the_controller_chords_answer_before_the_profile_bindings() {
        // F13–F24 are the pad's own keys: retail binds none of them, so a
        // profile that puts sell on L still leaves the pad's X on the cursor.
        let bindings = HotkeyBindings::reload_from_ini_bytes(Some(b"[Hotkey]\nToggleSell=76\n"));
        assert_eq!(bindings.command_at(76), Some(HotkeyCommand::ToggleSell));
        for (key, command) in PAD_CHORD_KEYS {
            assert_eq!(pad_chord_command(key), Some(command), "key 0x{key:02x}");
            assert_eq!(
                bindings.command_at(key),
                None,
                "0x{key:02x} belongs to the pad, not to the profile"
            );
        }
    }

    /// The pad's keys are the console's alone: a desktop keyboard's own
    /// Num Lock, Pause and Insert run nothing until the player binds them.
    #[cfg(not(target_os = "horizon"))]
    #[test]
    fn a_desktop_keyboard_keeps_the_keys_the_controller_chords_use() {
        let press = |bindings: &HotkeyBindings, key| {
            bindings.resolve_event(
                &Key::Named(key),
                KeyLocation::Standard,
                ModifiersState::empty(),
            )
        };
        let mut bindings = HotkeyBindings::default();
        for key in [
            NamedKey::NumLock,
            NamedKey::Pause,
            NamedKey::Insert,
            NamedKey::ScrollLock,
            NamedKey::F13,
        ] {
            assert_eq!(
                press(&bindings, key),
                HotkeyResolution::Unhandled,
                "{key:?}"
            );
        }
        bindings.assign(HotkeyCommand::StopObject, 0x2d).unwrap();
        assert_eq!(
            press(&bindings, NamedKey::Insert),
            HotkeyResolution::Command(HotkeyCommand::StopObject)
        );
    }
}

#[cfg(all(test, tests_app_leaf))]
mod modifier_owner_tests {
    use super::*;

    #[derive(Default)]
    struct Views {
        held: HeldModifierKeys,
        live: ModifiersState,
        gameplay: ModifiersState,
    }

    impl Views {
        fn edge(&mut self, code: KeyCode, pressed: bool, paused: bool) -> bool {
            self.edge_with_logical(code, None, pressed, paused)
        }

        fn edge_with_logical(
            &mut self,
            code: KeyCode,
            logical: Option<&Key>,
            pressed: bool,
            paused: bool,
        ) -> bool {
            record_modifier_key(
                &mut self.held,
                &mut self.live,
                &mut self.gameplay,
                code,
                logical,
                pressed,
                paused,
            )
        }
    }

    #[test]
    fn child_capture_modifier_and_parent_release_do_not_leak_into_resumed_commands() {
        let mut views = Views::default();
        assert!(views.edge(KeyCode::ShiftLeft, true, true));
        assert!(views.edge(KeyCode::ControlLeft, true, true));
        assert_eq!(modifier_bits(views.live), 0x300);
        assert!(views.gameplay.is_empty());
        // Back returns to pausedBBB while keys remain held; key-up occurs there.
        assert!(views.edge(KeyCode::ShiftLeft, false, true));
        assert!(views.edge(KeyCode::ControlLeft, false, true));
        assert!(views.live.is_empty());
        assert!(views.gameplay.is_empty());
        assert!(views.edge(KeyCode::AltLeft, true, false));
        assert_eq!(views.live, views.gameplay);
        assert_eq!(modifier_bits(views.gameplay), 0x400);
    }

    /// A non-modifier key leaves both views untouched, and the two sides of a
    /// modifier are held independently: Control stays down until both are up.
    #[test]
    fn modifier_sides_release_independently() {
        let mut views = Views::default();
        assert!(!views.edge(KeyCode::KeyA, true, false));
        assert!(views.gameplay.is_empty());
        assert!(views.edge(KeyCode::ControlLeft, true, false));
        assert!(views.edge(KeyCode::ControlRight, true, false));
        assert!(views.edge(KeyCode::ControlLeft, false, false));
        assert_eq!(views.gameplay, ModifiersState::CONTROL);
        assert!(views.edge(KeyCode::ControlRight, false, false));
        assert!(views.gameplay.is_empty());
    }

    /// XKB's `ctrl:nocaps` leaves Caps Lock's hardware code in place and names
    /// the key Control, and Wayland sends that code whatever the compositor
    /// remapped: the logical identity has to count (issue #5380). The bit is
    /// side-agnostic, so a physical Control beside it stays held.
    #[test]
    fn a_key_the_layout_maps_to_control_counts_as_control() {
        let mut views = Views::default();
        let control = Key::Named(NamedKey::Control);
        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&control), true, false));
        assert_eq!(views.gameplay, ModifiersState::CONTROL);
        assert!(views.edge(KeyCode::ControlLeft, true, false));
        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&control), false, false));
        assert_eq!(
            views.gameplay,
            ModifiersState::CONTROL,
            "the physical Control is still down"
        );
        assert!(views.edge(KeyCode::ControlLeft, false, false));
        assert!(views.gameplay.is_empty());
        // Unmodified Caps Lock names itself: no modifier, as before.
        let caps_lock = Key::Named(NamedKey::CapsLock);
        assert!(!views.edge_with_logical(KeyCode::CapsLock, Some(&caps_lock), true, false));
        // A key the layout maps to Control has no modifier code of its own.
        assert!(views.edge_with_logical(KeyCode::SuperLeft, Some(&control), true, false));
        assert_eq!(views.gameplay, ModifiersState::CONTROL);
        assert!(views.edge_with_logical(KeyCode::SuperLeft, Some(&control), false, false));
        assert!(views.gameplay.is_empty());
    }

    /// Two non-modifier keys can be mapped to the same modifier at once.
    /// Releasing one must not clear the other's held contribution.
    #[test]
    fn two_layout_keys_mapped_to_control_release_independently() {
        let mut views = Views::default();
        let control = Key::Named(NamedKey::Control);
        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&control), true, false));
        assert!(views.edge_with_logical(KeyCode::SuperLeft, Some(&control), true, false));
        assert_eq!(views.gameplay, ModifiersState::CONTROL);

        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&control), false, false));
        assert_eq!(
            views.gameplay,
            ModifiersState::CONTROL,
            "SuperLeft still contributes Control"
        );

        assert!(views.edge_with_logical(KeyCode::SuperLeft, Some(&control), false, false));
        assert!(views.gameplay.is_empty());
    }

    /// AltRight reports AltGraph on some European layouts; its code still makes
    /// the key Alt, so a layout's label does not take the modifier away.
    #[test]
    fn a_modifier_code_keeps_its_side_when_its_logical_key_is_not_one() {
        let mut views = Views::default();
        let alt_graph = Key::Named(NamedKey::AltGraph);
        assert!(views.edge_with_logical(KeyCode::AltRight, Some(&alt_graph), true, false));
        assert_eq!(views.gameplay, ModifiersState::ALT);
        assert!(!views.edge(KeyCode::KeyA, true, false));
        assert_eq!(views.gameplay, ModifiersState::ALT);
        assert!(views.edge_with_logical(KeyCode::AltRight, Some(&alt_graph), false, false));
        assert!(views.gameplay.is_empty());
    }

    #[test]
    fn super_keys_track_sides_independently_and_accept_logical_remaps() {
        let mut views = Views::default();
        assert!(views.edge(KeyCode::SuperLeft, true, false));
        assert_eq!(views.gameplay, ModifiersState::SUPER);
        assert!(views.edge(KeyCode::SuperRight, true, false));
        assert!(views.edge(KeyCode::SuperLeft, false, false));
        assert_eq!(views.gameplay, ModifiersState::SUPER);
        assert!(views.edge(KeyCode::SuperRight, false, false));
        assert!(views.gameplay.is_empty());

        let meta = Key::Named(NamedKey::Meta);
        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&meta), true, false));
        assert_eq!(views.gameplay, ModifiersState::SUPER);
        assert!(views.edge_with_logical(KeyCode::CapsLock, Some(&meta), false, false));
        assert!(views.gameplay.is_empty());

        let super_key = Key::Named(NamedKey::Super);
        assert!(views.edge_with_logical(KeyCode::F13, Some(&super_key), true, false));
        assert_eq!(views.gameplay, ModifiersState::SUPER);
        views.held.clear();
        assert!(views.held.state().is_empty());
    }
}
