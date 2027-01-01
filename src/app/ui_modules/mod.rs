//! Client extension modules (`ui.wasm`, RFC 0001 section 10, phase 2).
//!
//! The mod's and the map's `ui.wasm` run on the main thread once per
//! render frame, or once per tick when ticks outlast their interval ("Frame
//! order"): [`UiModules::render_frame`] gathers the frame's client
//! events, calls `client_on_events`, then `client_on_render`. Never during
//! catch-up; a rejoining player's modules get `client_on_start` once it
//! ends. Imports reach the game through [`host::FrameHost`], which hands
//! each call to its owner:
//!
//! - [`tree`]: nodes, the cursor, pointer routing (`Click`, `Hover`,
//!   `Dismiss`, `MapClick`, the drags of `Draggable` nodes).
//! - [`reads`]: `client_get`/`find`/`var_get`/`lookup` under this player's
//!   view.
//! - [`local`]: client actions, camera and local settings, hotkeys,
//!   selection changes, `Notify` and `SimEvent`, orders and messages into
//!   the command stream.
//! - [`storage`]: each source's local key-value store.
//!
//! The tree's nodes are laid out and drawn with the frame ([`paint`]).
//!
//! ## Lifetime
//!
//! The loader reads the modules' bytes with the scenario
//! ([`UiModuleSources::read`], beside `rules.wasm`); [`install`] builds the
//! match's [`UiModules`] once the world and its presentation are in place,
//! loading the mod's module, then the map's (unless the mod says
//! `[VeraWasm] MapUI=no`), each with its render-frame budget
//! (`UIBudget=`, `MapUIBudget=`), and runs `client_init`. They live in
//! `MatchState::ui_modules`, an `Option` that stays `None` for a match
//! without client modules or map `[VeraUI]` parts, so such a match pays
//! nothing. A new scenario or a restored save drops them and their nodes
//! ([`drop_modules`], from `reset_scenario_exit_runtime`).
//!
//! A save carries no client module (RFC 10): a restored match reads the
//! same sources again ([`UiModuleSources::read_restored`], the saved map's
//! file read again) and goes through the same [`install`], so its modules
//! start afresh, `client_init` then `client_on_start` on its first frame,
//! with their local storage as they left it.
//!
//! ## Frame order
//!
//! Per simulation frame, at the tick's tail (`sim_tick::after_frame`):
//! [`collect_sim_outbox`] takes the simulation's client outbox and keeps it
//! for the next render frame; during catch-up it is dropped.
//!
//! Per render frame (`App::render_frame`, after the match service and before
//! the picture is judged), [`render_frame`]. It reads the live world, which a
//! tick on the simulation thread has for itself (docs/en/sim-thread.md): a
//! picture drawn beside one leaves the modules' frame owed, and the next pass
//! gives it once the tick is back, before it lends another
//! ([`FrameCall::BeforeTick`]). Each frame:
//!
//! 1. Catch-up (a rejoin's restore or a watcher catching up): nothing runs;
//!    the outbox is dropped and `client_on_start` is owed again.
//! 2. `client_on_start` for each module, once since load or catch-up.
//! 3. `local.deliver_outbox` (the kept `Notify`/`SimEvent`s), then
//!    `local.observe_selection`.
//! 4. The tree's pointer events (for every module), then per module, mod
//!    first: its local events, `begin_frame`, `client_on_events`,
//!    `client_on_render(dt, alpha)`.
//! 5. Log lines to the in-game console; queued commands into the local
//!    player's command path; `local::apply` for the other effects.
//!
//! A fault disables that module alone: its nodes go
//! ([`tree::UiTree::remove_source`]), its player is told once, and the match
//! plays on (RFC section 3, "Error model").
//!
//! Input reaches the tree before the game ([`pointer_moved`],
//! [`pointer_button`], [`key_escape`]); a key the game did not use goes to
//! the modules' hotkeys ([`key_unused`]), which know the game's bound keys
//! ([`rebind_game_keys`]). While a `Draggable` node holds the pointer
//! ([`holds_pointer`]) nothing else in the match follows it.

pub(crate) mod field;
pub(crate) mod host;
pub(crate) mod local;
pub mod paint;
pub(crate) mod reads;
pub(crate) mod status;
pub(crate) mod storage;
pub(crate) mod tree;

use std::path::PathBuf;
use std::sync::Arc;

use vera20k_gui::Gui;
use vera20k_wasm_ext::{ClientEvent, ClientModule, Fault, Limits};

pub(crate) use vera20k_wasm_ext::client::Source;

/// Check the host interface and resource limits before a downloaded module
/// becomes selectable. No match callbacks or player orders run here.
pub fn validate_library_guest(
    kind: crate::util::mod_library::PackageKind,
    bytes: &[u8],
) -> Result<(), String> {
    use crate::util::mod_library::PackageKind;
    use vera20k_wasm_ext::{Export, SimModule};
    let has_callback = match kind {
        PackageKind::Bot => SimModule::load(bytes, Limits::BOT).map(|module| {
            [Export::ScenarioStart, Export::Events, Export::Frame]
                .into_iter()
                .any(|export| module.has_export(export))
        }),
        PackageKind::Copilot => ClientModule::load(
            bytes,
            Limits::PLAYER,
            vera20k_wasm_ext::client::CLIENT_FRAME_BUDGET,
        )
        .map(|module| {
            ["client_on_start", "client_on_events", "client_on_render"]
                .into_iter()
                .any(|export| module.has_export(export))
        }),
        PackageKind::Mod => return Err("Expected a bot or co-pilot".into()),
    }
    .map_err(|error| error.to_string())?;
    has_callback
        .then_some(())
        .ok_or_else(|| "Missing bot or co-pilot callbacks".into())
}

/// Host-internal identity of a loaded client `ui.wasm` slot.
///
/// Preserves the guest ABI (`vera20k_wasm_ext_abi::Source` stays unchanged:
/// every mod layer still sees `Source::Mod`) while isolating GUI nodes,
/// events, hotkeys, faults, rate-limit windows, and `Command::ModuleMessage`
/// routing across stacked Multi-Mod `ui.wasm` layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SlotOrigin {
    Mod(u8),
    Map,
    Player,
}

impl SlotOrigin {
    pub(crate) const fn of_source(source: Source) -> Self {
        match source {
            Source::Mod => Self::Mod(0),
            Source::Map => Self::Map,
            Source::Player => Self::Player,
        }
    }

    pub(crate) const fn abi_source(self) -> Source {
        match self {
            Self::Mod(_) => Source::Mod,
            Self::Map => Source::Map,
            Self::Player => Source::Player,
        }
    }

    pub(crate) const fn gui_origin(self) -> vera20k_gui::Origin {
        match self {
            Self::Mod(0) => tree::MOD_MODULE,
            Self::Mod(k) => vera20k_gui::Origin::External(100 + k as u16),
            Self::Map => tree::MAP_MODULE,
            Self::Player => tree::PLAYER_MODULE,
        }
    }

    /// Wire source byte for `Command::ModuleMessage`, or `None` when this slot
    /// cannot send messages to a simulation module (e.g. a co-pilot, or a
    /// Multi-Mod `ui.wasm` whose source mod ships no `rules.wasm`).
    pub(crate) const fn message_wire_source(self, rules_layer: Option<u8>) -> Option<u8> {
        match self {
            Self::Mod(_) => match rules_layer {
                Some(0) => Some(0),
                Some(k) => Some(crate::sim::command::MODULE_MESSAGE_MOD_LAYER_BASE + k),
                None => None,
            },
            Self::Map => Some(1),
            Self::Player => None,
        }
    }

    #[cfg(test)]
    pub(crate) const fn is_mod(self) -> bool {
        matches!(self, Self::Mod(_))
    }

    pub(crate) const fn is_player(self) -> bool {
        matches!(self, Self::Player)
    }
}

/// One staged Multi-Mod `ui.wasm` layer read from `vera-multimod/wasm-order.ini`.
#[derive(Clone)]
pub struct UiModLayer {
    pub bytes: Arc<[u8]>,
    pub label: String,
    pub storage_key: String,
    /// Paired `rules.wasm` layer index (`0` -> `Mod`, `k >= 1` -> `ModLayer(k)`),
    /// or `None` when this mod ships no `rules.wasm`.
    pub rules_layer: Option<u8>,
}

use crate::app::PlatformState;
use crate::app::config::Config;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_rules::ShellRules;
use crate::app::strings::Strings;
use crate::audio::sfx::SfxPlayer;
use crate::rules::ini_parser::IniFile;
use crate::sim::ext_modules::{ClientOutbox, MapUi, WasmPolicy};
use crate::ui::game_screen::GameScreen;
use crate::util::time::Instant;
use host::FrameHost;
use local::{LocalEffects, LocalInputs, LocalState};
use reads::{ClientView, LocalFacts};
use storage::Storage;
use tree::UiTree;

use crate::app::ui_sound::{UiSounds, play_ui_sounds};
pub(crate) use crate::sim::ext_modules::client_reads::Viewer;

/// Narrow disjoint context for running client extension modules (`ui.wasm`).
pub struct UiModuleCtx<'a> {
    pub platform: &'a PlatformState,
    pub config: &'a Config,
    pub renderer: &'a RendererState,
    pub diag: &'a DiagnosticsState,
    pub frontend: PresentationFrontend<'a>,
    pub match_state: PresentationMatchMut<'a>,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a ProcessAssets,
    pub strings: &'a Strings,
    pub sfx_player: &'a mut Option<SfxPlayer>,
    pub settings: &'a RetailOptionsProfile,
}

/// Module log lines shown in the console per module and render frame; the
/// rest go to the log file only (as the simulation modules' `log`).
const SHOWN_LOG_LINES: usize = 8;
/// Section prefix of a map's own interface parts (`[VeraUI]`,
/// `[VeraUI.<part>]`, RFC 10 "Static layouts").
const MAP_LAYOUT_PREFIX: &str = "VeraUI";

/// What the loader read for the match's client modules, before the world is
/// installed: the bytes, the map's `[VeraUI]` sections and its storage key.
#[derive(Default)]
pub struct UiModuleSources {
    pub mod_module: Option<Arc<[u8]>>,
    /// Ordered Multi-Mod `ui.wasm` layers when `vera-multimod/wasm-order.ini`
    /// lists `[UI]` entries; empty on single-mod launches.
    pub mod_layers: Vec<UiModLayer>,
    pub map_module: Option<Vec<u8>>,
    /// The map's `[VeraUI]` and `[VeraUI.<part>]` sections, if any.
    pub map_layout: Option<IniFile>,
    /// `[VeraWasm] StorageId=`, else the map's file name.
    pub map_storage_id: String,
    /// The `[VeraStatus]` sections of the mod's `veraui.ini` and of the map
    /// ([`status`]).
    pub mod_status: Option<IniFile>,
    pub map_status: Option<IniFile>,
    /// Why a module could not be read; told to the player, the match plays
    /// without it.
    pub problems: Vec<String>,
}

impl UiModuleSources {
    /// The mod's loose `ui.wasm` (as `rules.wasm`,
    /// `PreparedExtModules::read_mod_file`) and the map's embedded one
    /// (`[VeraWasmUIPack]`). A client module is presentation only, so one
    /// that cannot be read is left out with a notice instead of stopping
    /// the match.
    pub fn read(
        assets: &crate::assets::asset_manager::AssetManager,
        map: &IniFile,
        map_source: &crate::map::source::LoadedMapSource,
    ) -> Self {
        let mut sources = Self::default();
        let mut loaded_from_manifest = false;
        if let Some(mod_dir) = assets.mod_dir() {
            match crate::util::multi_mod_manifest::WasmOrderManifest::read_from_mod_dir(mod_dir) {
                Ok(Some(manifest)) if !manifest.ui.is_empty() => {
                    loaded_from_manifest = true;
                    for entry in manifest.ui {
                        match crate::util::multi_mod_manifest::read_staged_file_bounded(
                            mod_dir,
                            &entry.relative_path,
                            crate::map::ext_module_pack::MAX_MODULE_BYTES,
                        ) {
                            Ok(Some(bytes)) => sources.mod_layers.push(UiModLayer {
                                bytes,
                                label: entry.label,
                                storage_key: entry.storage_key,
                                rules_layer: entry.rules_layer,
                            }),
                            Ok(None) => sources.problems.push(format!(
                                "the mod's {}: missing from staged folder",
                                entry.relative_path
                            )),
                            Err(error) => sources
                                .problems
                                .push(format!("the mod's {}: {error}", entry.relative_path)),
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => sources.problems.push(format!("the mod's ui.wasm manifest: {error}")),
            }
        }
        if !loaded_from_manifest {
            match assets
                .read_mod_file_bounded("ui.wasm", crate::map::ext_module_pack::MAX_MODULE_BYTES)
            {
                Ok(bytes) => sources.mod_module = bytes,
                Err(error) => sources.problems.push(format!("the mod's ui.wasm: {error}")),
            }
        }
        match crate::map::ext_module_pack::ui_module(map) {
            Ok(bytes) => sources.map_module = bytes,
            Err(error) => sources.problems.push(format!("the map's ui.wasm: {error}")),
        }
        let layout: Vec<_> = map
            .section_names()
            .into_iter()
            .filter(|name| is_map_layout_section(name))
            .filter_map(|name| map.section(name).cloned())
            .collect();
        if !layout.is_empty() {
            sources.map_layout = Some(IniFile::from_sections(layout));
        }
        sources.map_status = status_sections(map);
        sources.mod_status = assets
            .get_with_source_ref(crate::ui::match_layout::FILE_NAME)
            .and_then(|(bytes, _)| {
                let mut complete = bytes.to_vec();
                complete.push(b'\n');
                IniFile::from_bytes(&complete).ok()
            })
            .and_then(|ini| status_sections(&ini));
        sources.map_storage_id = map
            .section_or_empty(crate::map::ext_module_pack::SECTION)
            .read_name("StorageId", 64)
            .map(str::to_owned)
            .unwrap_or_else(|| map_file_name(map_source));
        sources
    }

    /// A restored save's sources (`match_runtime::restore`): the mod's
    /// `ui.wasm` as [`Self::read`] reads it, and the map's parts from the
    /// saved map's file, read again
    /// ([`crate::map::source::reread_saved_map_ini`]; a save does not carry
    /// the map's INI). A map file that is gone or changed leaves the map's
    /// parts out, logged; the mod's module still loads.
    pub fn read_restored(
        assets: &crate::assets::asset_manager::AssetManager,
        map_source: &crate::map::source::LoadedMapSource,
        ra2_dir: Option<&std::path::Path>,
        launch_dir: Option<&std::path::Path>,
    ) -> Self {
        let map = ra2_dir.map_or(Ok(None), |ra2_dir| {
            crate::map::source::reread_saved_map_ini(map_source, ra2_dir, launch_dir, assets)
        });
        let map = match map {
            Ok(map) => map.unwrap_or_else(IniFile::empty),
            Err(error) => {
                log::warn!(
                    target: "ext_module",
                    "the saved map is not read again for its client modules: {error:#}"
                );
                IniFile::empty()
            }
        };
        Self::read(assets, &map, map_source)
    }

    fn is_empty(&self) -> bool {
        self.mod_module.is_none()
            && self.mod_layers.is_empty()
            && self.map_module.is_none()
            && self.map_layout.is_none()
            && self.mod_status.is_none()
            && self.map_status.is_none()
    }
}

/// `ini`'s `[VeraStatus]` sections ([`status::is_status_section`]), if any.
fn status_sections(ini: &IniFile) -> Option<IniFile> {
    let sections: Vec<_> = ini
        .section_names()
        .into_iter()
        .filter(|name| status::is_status_section(name))
        .filter_map(|name| ini.section(name).cloned())
        .collect();
    (!sections.is_empty()).then(|| IniFile::from_sections(sections))
}

/// `VeraUI` or `VeraUI.<part>`, case as the INI reader keeps it.
pub fn is_map_layout_section(name: &str) -> bool {
    name.split_at_checked(MAP_LAYOUT_PREFIX.len())
        .is_some_and(|(prefix, rest)| {
            prefix.eq_ignore_ascii_case(MAP_LAYOUT_PREFIX)
                && (rest.is_empty() || rest.starts_with('.'))
        })
}

/// The map's file name, the default map storage key (RFC 10, "Storage").
fn map_file_name(source: &crate::map::source::LoadedMapSource) -> String {
    use crate::map::source::LoadedMapSource as S;
    match source {
        S::Loose { path, .. } => path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned(),
        S::Mix { logical_name, .. } | S::Bundled { logical_name, .. } => logical_name.clone(),
        S::Generated { seed_name, .. } => seed_name.clone(),
        S::LegacyFallback { label } => label.clone(),
    }
}

/// One loaded client module.
struct Slot {
    origin: SlotOrigin,
    source: Source,
    /// Paired `rules.wasm` layer index for `SlotOrigin::Mod(_)`, or `None`.
    rules_layer: Option<u8>,
    label: Option<String>,
    module: ClientModule,
    storage: Storage,
}

/// Where in a frame-loop pass [`render_frame`] is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameCall {
    /// The last tick is back and the next one not yet lent: only for a frame
    /// a picture left owed.
    BeforeTick,
    /// With the pass's picture.
    Picture,
}

/// Whose turn the modules' frame is. A picture drawn beside a lent tick
/// leaves it owed: when a tick takes longer than its interval, each pass lends
/// the next one before it draws, so no picture finds the world home.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FrameTurn {
    /// The next picture's.
    #[default]
    Picture,
    /// The next pass's that has the world home.
    Owed,
    /// Given before a tick: the picture that follows has had its frame.
    Given,
}

impl FrameTurn {
    /// Whether the modules run at this call, `home` when the world is not
    /// lent to a tick.
    fn due(&mut self, call: FrameCall, home: bool) -> bool {
        let (due, next) = match (call, home, *self) {
            (FrameCall::BeforeTick, true, Self::Owed) => (true, Self::Given),
            (FrameCall::BeforeTick, _, turn) => (false, turn),
            (FrameCall::Picture, false, _) => (false, Self::Owed),
            (FrameCall::Picture, true, turn) => (turn != Self::Given, Self::Picture),
        };
        *self = next;
        due
    }
}

/// The match's loaded client modules and their per-match state.
pub struct UiModules {
    /// Mod first, then map (RFC section 5's source order).
    slots: Vec<Slot>,
    /// The mod's `[VeraWasm] MapUI=`.
    map_ui: MapUi,
    /// The modules' nodes, on the match's own `Gui`
    /// (`MatchPresentationState::dialog_ui`), beside the engine's and the
    /// `veraui.ini` parts (RFC 10, "Node ownership").
    tree: UiTree,
    /// What the tree's layers draw ([`paint`]).
    huds: paint::ModuleHuds,
    /// The pictures the tree's nodes name, found as they are named
    /// ([`paint`]).
    art: crate::render::sidebar_chrome::NamedPictures,
    /// The picture files (PNG, APNG, WebP) they name instead, drawn as the
    /// files show them ([`paint`]).
    pictures: crate::render::ui_pictures::UiPictures,
    /// The status templates over the battlefield ([`status`]).
    status: status::ModuleStatus,
    /// The decorations' revision the frames' local looks were last made
    /// from ([`publish_local_looks`]).
    published_looks: Option<u64>,
    local: LocalState,
    /// `client_on_start` given since load or the last catch-up.
    started: bool,
    /// What the simulation's frames since the last render frame sent the
    /// clients ([`collect_sim_outbox`]).
    outbox: ClientOutbox,
    /// The last render frame, for `dt`.
    last_render: Option<Instant>,
    turn: FrameTurn,
    /// When the modules were made: the start of the interface's clock, by
    /// which the picture files' animations play ([`Self::clock_ms`]).
    epoch: Instant,
    /// Buttons (bit 0 left, bit 1 right) whose press the tree consumed: their
    /// release is the tree's too.
    consumed_buttons: u8,
    /// Lines for the console that came before it could show them (load).
    pending_lines: Vec<(String, bool)>,
    /// Precomputed dynamic hidden-section gate for `client_rules_get`, built
    /// once at `install` so every render-frame lookup is O(1).
    rules_gate: Option<reads::ClientRulesGate>,
}

/// What one round of calls left for the app.
#[derive(Default)]
struct CallOutput {
    effects: LocalEffects,
    /// (line, is a fault) for the in-game console.
    lines: Vec<(String, bool)>,
}

impl UiModules {
    /// Native panel actions and mod UI actions share the same message limits.
    pub fn try_mod_message(&mut self, frame: u32, send: impl FnOnce() -> bool) -> bool {
        self.local.try_message_slot(Source::Mod, frame, send)
    }

    /// Visible drawers in frame pixels. Decorative overlays do not claim a dock.
    pub(crate) fn panel_rects<'a>(
        &'a self,
        gui: &'a Gui,
    ) -> impl Iterator<Item = crate::ui::sidebar::Rect> + 'a {
        self.tree
            .panel_rects(gui)
            .map(|r| crate::ui::sidebar::Rect {
                x: r.x as f32,
                y: r.y as f32,
                w: r.w as f32,
                h: r.h as f32,
            })
    }

    /// Forget the pictures, drawn on a device that is gone: the nodes name
    /// them again on the next paint (`App::recover_graphics`).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn forget_art(&mut self) {
        self.art = Default::default();
        self.pictures.forget();
    }

    /// Native status families hidden by loaded module status templates.
    pub(crate) fn status_hidden(&self) -> u8 {
        self.status.hidden()
    }

    /// What a module's `ItemTooltips` on cameo grid `grid` adds to type
    /// `type_name`'s tooltip (appendix 7.10), for the sidebar's cameo tips.
    pub(crate) fn item_tooltip(
        &self,
        grid: vera20k_gui::NodeId,
        type_name: &str,
    ) -> Option<String> {
        self.tree.item_tooltip(grid, type_name)
    }

    /// The texture the named pictures are in, once one was found.
    pub(crate) fn picture_texture(&self) -> Option<&crate::render::batch::BatchTexture> {
        self.art.texture()
    }

    /// The interface's clock: milliseconds since the modules were made. The
    /// picture files' animations play by it (`render::ui_pictures`).
    pub(crate) fn clock_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// What the shown animations show on the interface's clock as last set
    /// (`UiTree::set_clock`): the nodes' (`UiTree::art_phase`), and the
    /// decorations', markers' and status templates', which play from the
    /// clock's start. Folded into one number for the redraw gate
    /// (`paint::layers_key`).
    pub(crate) fn art_phase(&self, gui: &vera20k_gui::Gui) -> u64 {
        let mut phase = self.tree.art_phase(gui, &self.pictures);
        if !self.pictures.animates() {
            return phase;
        }
        let now = self.tree.clock();
        for name in self.tree.attached_art().chain(self.status.art_names()) {
            if let Some(timeline) = self.pictures.timeline(name).filter(|t| t.total() > 0) {
                let frame = timeline.frame_at(now, true) as u64;
                phase = phase.wrapping_mul(0x100_0000_01b3).wrapping_add(frame + 1);
            }
        }
        phase
    }

    /// Picture sheet `sheet`'s texture (`render::ui_pictures`).
    pub(crate) fn picture_sheet(&self, sheet: u16) -> Option<&crate::render::batch::BatchTexture> {
        self.pictures.sheet(sheet)
    }

    fn new(map_ui: MapUi) -> Self {
        Self {
            slots: Vec::new(),
            map_ui,
            tree: UiTree::new(),
            huds: paint::ModuleHuds::default(),
            art: Default::default(),
            pictures: Default::default(),
            status: status::ModuleStatus::default(),
            published_looks: None,
            local: LocalState::new(),
            started: false,
            outbox: ClientOutbox::default(),
            last_render: None,
            turn: FrameTurn::default(),
            epoch: Instant::now(),
            consumed_buttons: 0,
            pending_lines: Vec::new(),
            rules_gate: None,
        }
    }

    /// Runs `call` on every loaded module, mod first. A fault disables that
    /// module: its nodes go and its player is told.
    fn call_each(
        &mut self,
        gui: &mut Gui,
        base: &ClientView<'_>,
        inputs: &LocalInputs,
        out: &mut CallOutput,
        mut call: impl FnMut(&mut ClientModule, &mut FrameHost<'_, '_>) -> Result<(), Fault>,
    ) {
        let Self {
            slots,
            map_ui,
            tree,
            pictures,
            local,
            status,
            rules_gate,
            ..
        } = self;
        let mut failed = Vec::new();
        for (index, slot) in slots.iter_mut().enumerate() {
            let mut log = Vec::new();
            // Names without a `mod.`/`map.` prefix are the caller's own.
            let view = ClientView {
                source: slot.source,
                rules_gate: base.rules_gate.or(rules_gate.as_ref()),
                ..*base
            };
            let result = {
                let mut host = FrameHost {
                    origin: slot.origin,
                    source: slot.source,
                    rules_layer: slot.rules_layer,
                    map_ui: *map_ui,
                    view: &view,
                    inputs,
                    gui: &mut *gui,
                    tree: &mut *tree,
                    pictures: &*pictures,
                    status: &mut *status,
                    local: &mut *local,
                    storage: &mut slot.storage,
                    effects: &mut out.effects,
                    log: &mut log,
                };
                call(&mut slot.module, &mut host)
            };
            out.lines.extend(
                log.into_iter()
                    .take(SHOWN_LOG_LINES)
                    .map(|line| (line, false)),
            );
            if let Err(fault) = result {
                failed.push((index, fault));
            }
        }
        for (index, fault) in failed.into_iter().rev() {
            let slot = self.slots.remove(index);
            self.tree.remove_origin_slot(gui, slot.origin);
            self.local.deactivate_origin(slot.origin);
            if matches!(slot.origin, SlotOrigin::Mod(0) | SlotOrigin::Map | SlotOrigin::Player) {
                self.status
                    .remove_origin(status::StatusOrigin::of_module(slot.source));
            }
            let who = slot
                .label
                .as_deref()
                .unwrap_or_else(|| source_label(slot.source));
            let reason = format!("{who} ui.wasm {fault}");
            log::warn!(target: "ext_module", "client module stopped: {reason}");
            out.lines.push((reason, true));
        }
    }

    /// One render frame of every module (see the module docs, "Frame
    /// order"), steps 2..4.
    fn run_frame(
        &mut self,
        gui: &mut Gui,
        view: &ClientView<'_>,
        inputs: &LocalInputs,
        selected: &[u64],
        dt: f32,
        out: &mut CallOutput,
    ) {
        if !self.started {
            self.started = true;
            self.call_each(gui, view, inputs, out, |module, host| module.start(host));
        }
        let outbox = std::mem::take(&mut self.outbox);
        self.local.deliver_outbox(&outbox, view);
        self.local.observe_selection(selected);
        self.local
            .observe_placement(inputs.placement, inputs.placement_submits);
        let mut tree_events = self.tree.take_events_by_origin();
        let mut per_origin: Vec<(SlotOrigin, Vec<ClientEvent>)> = self
            .slots
            .iter()
            .map(|slot| {
                let mut events = tree_events.remove(&slot.origin).unwrap_or_default();
                self.local.take_events_for_origin(slot.origin, &mut events);
                (slot.origin, events)
            })
            .collect();
        // Render-frame interpolation: the picture shows the latest finished
        // simulation frame as it is, so no fraction of the next one.
        let alpha = 0.0;
        self.call_each(gui, view, inputs, out, |module, host| {
            let events = per_origin
                .iter_mut()
                .find(|(origin, _)| *origin == host.origin)
                .map(|(_, events)| std::mem::take(events))
                .unwrap_or_default();
            module.begin_frame();
            if !events.is_empty() {
                let clicks = events
                    .iter()
                    .filter(|event| host.tree.module_input_for_origin(host.origin, event))
                    .count();
                host.local.begin_input_for_origin(host.origin, &events, clicks);
                let handled = module.events(host, &events);
                host.local.end_input();
                handled?;
            }
            module.render(host, dt, alpha)
        });
    }
}

/// The match's merged scenario rules INI for `client_rules_get`: prefers the
/// simulation's own `ExtModules` copy when simulation modules are installed
/// (so client and simulation `rules_get` agree even after map terrain-type
/// allocation), falling back to the process rules owner (available for fresh
/// matches and restored saves even without simulation modules).
fn scenario_rules_ini<'a>(
    process_assets: &'a ProcessAssets,
    runtime: &'a crate::sim::runtime::SimRuntime,
) -> Option<&'a IniFile> {
    runtime.simulation.ext_modules().rules_ini().or_else(|| {
        process_assets
            .native_rules()
            .and_then(|rules| rules.saved_scenario_rules())
            .map(|processed| processed.ini())
    })
}

fn source_label(source: Source) -> &'static str {
    match source {
        Source::Mod => "the mod's",
        Source::Map => "the map's",
        Source::Player => "the player's co-pilot",
    }
}

/// The storage key for a player-installed co-pilot file (`<stem>.wasm` -> `<stem>`).
fn copilot_storage_stem(file: &str) -> &str {
    file.len()
        .checked_sub(5)
        .filter(|&n| {
            file.get(n..)
                .is_some_and(|ext| ext.eq_ignore_ascii_case(".wasm"))
        })
        .and_then(|n| file.get(..n))
        .unwrap_or(file)
}

/// Match the policy used by the game when loading a map's client module.
pub fn allows_map_ui(assets: &ProcessAssets) -> bool {
    assets.native_rules().is_none_or(|rules| {
        MapUi::read(rules.selected_rules_root()) != MapUi::No
    })
}

/// Whether this match may load the local player's `[VERA] Copilot=` module
/// (`Source::Player`). Co-pilots run only where they may give orders: in
/// offline single-player matches with Allow Automation on, never in
/// online/LAN/WOL/Quick Match rooms, replays, live watching, or
/// observer/spectator seats. A campaign plays with the switch off.
fn copilot_session_allowed(
    automation_allowed: bool,
    session_mode: crate::app::match_runtime::session::SessionMode,
    lockstep_topology: bool,
    live_network_active: bool,
    watching: bool,
    replay: bool,
    spectator_or_observer: bool,
) -> bool {
    automation_allowed
        && session_mode.is_single_player()
        && !lockstep_topology
        && !live_network_active
        && !watching
        && !replay
        && !spectator_or_observer
}

/// Loads the configured player co-pilot module bytes, if any.
///
/// Without `report_missing`, a missing file (for example a stale
/// `Copilot=autoplay_copilot.wasm` saved before bundled co-pilot packaging was
/// dropped) or missing Copilots folder is logged rather than pushing a
/// per-match red error line to the in-game console. Existing unreadable,
/// symlink, non-file, or oversized entries still report their error.
fn load_copilot_bytes(
    copilot_file: &str,
    dirs: Option<Vec<PathBuf>>,
    report_missing: bool,
    lines: &mut Vec<(String, bool)>,
) -> Option<Vec<u8>> {
    if copilot_file.is_empty() {
        return None;
    }
    let Some(dirs) = dirs else {
        if report_missing {
            lines.push((
                format!("co-pilot {copilot_file}: no Copilots folder configured"),
                true,
            ));
        } else {
            log::info!(
                target: "ext_module",
                "saved co-pilot {copilot_file:?} skipped: no Copilots folder configured"
            );
        }
        return None;
    };
    match crate::bot_files::try_read_wasm_in_dirs(&dirs, copilot_file) {
        Ok(Some(bytes)) => Some(bytes),
        Ok(None) => {
            if report_missing {
                let searched: Vec<String> =
                    dirs.iter().map(|dir| dir.display().to_string()).collect();
                lines.push((
                    format!(
                        "co-pilot {copilot_file}: {copilot_file} in {}: not found",
                        searched.join(", ")
                    ),
                    true,
                ));
            } else {
                log::info!(
                    target: "ext_module",
                    "saved co-pilot {copilot_file:?} not found in Copilots folders; skipping"
                );
            }
            None
        }
        Err(error) => {
            lines.push((format!("co-pilot {copilot_file}: {error}"), true));
            None
        }
    }
}

/// Whether the match is catching up: a rejoin restoring the match or a
/// watcher playing its way to the present (RFC 11: client modules do not
/// run, notifications are suspended).
fn catching_up(match_state: PresentationMatch<'_>) -> bool {
    match_state
        .live_network
        .is_some_and(|live| live.restoring_match())
        || match_state
            .watcher_catching_up(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32)
}

/// This player's view (RFC 10, "Client reads"). A watcher is a spectator
/// that sees the whole map on the observer's view. Observer seats and shell
/// replays see the whole map. Read every frame as a live watcher changes view.
fn viewer(frontend: PresentationFrontend<'_>, match_state: PresentationMatch<'_>) -> Viewer {
    let spectator = |sees_whole_map| Viewer {
        house: 0,
        spectator: true,
        sees_whole_map,
    };
    if frontend.replays_playing {
        return spectator(true);
    }
    if match_state.is_watching() {
        return spectator(match_state.watching_whole_map());
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return spectator(false);
    };
    let sim = &runtime.simulation;
    match sim.session().current_house() {
        Some(house) if sim.session().is_observer_house(house) => spectator(true),
        Some(house) => match sim.houses().index_of(house) {
            Some(index) => Viewer {
                house: crate::sim::ext_modules::house_ref(index),
                spectator: false,
                sees_whole_map: false,
            },
            None => spectator(false),
        },
        None => spectator(false),
    }
}

/// The cell under a screen point when the point is over the battlefield.
fn battlefield_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    let (left, top, width, height) = viewport(platform, renderer, screen, presentation, settings);
    let inside = x >= left as f32
        && y >= top as f32
        && x < (left + width) as f32
        && y < (top + height) as f32;
    inside.then(|| crate::app::input::camera::screen_point_to_world_cell(input, sim_runtime, x, y))
}

/// Client nodes still get first refusal over the unit drawer, but the
/// terrain behind it cannot receive a map hover or a captured map click.
/// The viewport's camera cell is independent of pointer occlusion.
fn pointer_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> Option<(u16, u16)> {
    let (x, y) = input.cursor_position();
    if presentation.unit_panel().over_controls(x, y) {
        return None;
    }
    battlefield_cell(
        platform, renderer, screen, input, sim_runtime, presentation, settings, x, y,
    )
}

/// The battlefield's frame-pixel rect.
fn viewport(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> (u32, u32, u32, u32) {
    crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        settings,
    )
}

/// A direct network game sends several local ticks together. Reserve
/// mod message capacity on their common transfer frame. Solo and relay
/// games already dispatch every frame.
pub fn message_frame(
    runtime: &SimHost,
    live: Option<&crate::net::live_commands::LiveCommandSession>,
) -> u32 {
    let Some(game) = runtime.runtime() else {
        return 0;
    };
    let clock = game.simulation.session();
    let frame = clock.binary_frame();
    let rate = live
        .filter(|session| !session.dispatches_every_frame())
        .and_then(|_| clock.network_command_timing())
        .map(|timing| timing.frame_send_rate());
    transfer_frame(frame, rate)
}

fn transfer_frame(frame: u32, rate: Option<std::num::NonZeroU8>) -> u32 {
    let Some(rate) = rate else {
        return frame;
    };
    let cadence = u32::from(rate.get());
    frame.div_ceil(cadence).saturating_mul(cadence)
}

/// What the camera and settings references read this frame.
fn local_inputs(ctx: &UiModuleCtx<'_>) -> LocalInputs {
    let (left, top, width, height) = viewport(
        ctx.platform,
        ctx.renderer,
        ctx.frontend.screen,
        ctx.match_state.match_presentation,
        ctx.settings,
    );
    let centre = (
        left as f32 + width as f32 / 2.0,
        top as f32 + height as f32 / 2.0,
    );
    let input = &*ctx.match_state.input;
    let type_id = |name: &str| {
        let runtime = ctx.match_state.sim_runtime.runtime()?;
        runtime
            .resources
            .rules
            .type_handle(name)
            .map(|handle| handle.0)
    };
    let (submits, submitted) = input.building_placement_submits();
    LocalInputs {
        message_frame: message_frame(ctx.match_state.sim_runtime, ctx.match_state.live_network),
        camera_cell: battlefield_cell(
            ctx.platform,
            ctx.renderer,
            ctx.frontend.screen,
            input,
            ctx.match_state.sim_runtime,
            ctx.match_state.match_presentation,
            ctx.settings,
            centre.0,
            centre.1,
        ),
        placement: input.armed_building_type().and_then(type_id),
        placement_submits: (submits, submitted.and_then(type_id)),
    }
}

/// Builds the match's client modules once the world and its presentation
/// are installed (`loading::transitions::apply_map_load_result` for a new
/// match, `match_runtime::restore::commit_prepared_load` for a restored
/// save): the mod's `ui.wasm`, then the map's under `[VeraWasm] MapUI=`, the
/// player's co-pilot (`copilot_session_allowed`), the map's `[VeraUI]` parts,
/// then `client_init` for each module.
pub fn install(
    ctx: &mut UiModuleCtx<'_>,
    mod_key: &str,
    sources: UiModuleSources,
    allow_player_copilot: bool,
) {
    drop_modules(
        ctx.match_state.ui_modules,
        ctx.match_state.sim_runtime,
        ctx.match_state.match_presentation,
    );
    let mut lines: Vec<(String, bool)> = sources
        .problems
        .iter()
        .map(|problem| (problem.clone(), true))
        .collect();
    if ctx.match_state.sim_runtime.runtime().is_none() {
        return;
    }
    let viewer = {
        let match_view = ctx.match_state.as_view();
        viewer(ctx.frontend, match_view)
    };
    let copilot_allowed = allow_player_copilot && {
        let match_view = ctx.match_state.as_view();
        let simulation = &match_view
            .sim_runtime
            .runtime()
            .expect("checked above")
            .simulation;
        let sim_session = simulation.session();
        copilot_session_allowed(
            // A save keeps the switch its match began with, so the player's
            // current choice counts too.
            simulation.ext_modules().automation_allowed() && ctx.settings.automation_allowed(),
            match_view.session_mode(),
            sim_session.execution_topology().is_lockstep(),
            match_view.live_network.is_some(),
            match_view.is_watching()
                || match_view.session.local_connection_watches()
                || sim_session.watcher_observes(),
            ctx.frontend.replays_playing
                || match_view.match_diagnostics.is_replay_playback()
                || sim_session.replay_observer(),
            viewer.spectator,
        )
    };
    // Even without UI modules the match may have a separately configured
    // controller. LAN installs its approved guest later in startup.
    let controller_keys = copilot_allowed
        && crate::app::input::hotkeys::offline_controller_configured()
        && ctx.match_state.sim_runtime.runtime().is_some_and(|runtime| {
            crate::sim::ext_modules::player_proxy::PlayerAuthority::check_offline(
                &runtime.simulation,
            )
            .is_ok()
        });
    ctx.match_state.input.set_controller_keys(controller_keys);
    let copilot_file = if copilot_allowed {
        ctx.settings.copilot().trim()
    } else {
        if allow_player_copilot && !ctx.settings.copilot().trim().is_empty() {
            log::info!("The picked co-pilot stays out of this match: it may not give orders here");
        }
        ""
    };
    let copilot_bytes = load_copilot_bytes(
        copilot_file,
        ctx.config
            .game_config()
            .map(|cfg| cfg.paths.copilots_dirs()),
        false, // A stale saved selection should not interrupt a match.
        &mut lines,
    );
    if sources.is_empty() && lines.is_empty() && copilot_bytes.is_none() {
        return;
    }
    // Read from the mod's own rulesmd.ini each time, so a restored save
    // keeps the policy too: the simulation does not hold it. The budgets are
    // read with the room's `WasmBudget=`, as the match's start read them and
    // refused a bad one. A restored save is not refused, and its file or room
    // may have changed since, so an error there is shown and the defaults
    // apply.
    let (map_ui, policy) = ctx.process_assets.native_rules().map_or_else(
        || (MapUi::default(), Ok(WasmPolicy::default())),
        |rules| {
            let mod_rules = rules.selected_rules_root();
            (
                MapUi::read(mod_rules),
                WasmPolicy::read(mod_rules, rules.personal_rules().wasm_budget()),
            )
        },
    );
    let policy = policy.unwrap_or_else(|error| {
        lines.push((
            format!("{error}; client modules use the default budgets"),
            true,
        ));
        WasmPolicy::default()
    });
    let storage_root = storage_root(ctx.config);
    let mut ui = UiModules::new(map_ui);
    let mut load = |origin: SlotOrigin,
                    rules_layer: Option<u8>,
                    label: Option<String>,
                    bytes: &[u8],
                    limits: Limits,
                    root: &std::path::Path,
                    key: &str| {
        let source = origin.abi_source();
        match ClientModule::load(bytes, limits, policy.ui_budget_of(source)) {
            Ok(module) => ui.slots.push(Slot {
                origin,
                source,
                rules_layer,
                label,
                module,
                storage: Storage::open(root, key),
            }),
            Err(error) => {
                let who = label.as_deref().unwrap_or_else(|| source_label(source));
                lines.push((format!("{who} ui.wasm: {error}"), true));
            }
        }
    };
    if !sources.mod_layers.is_empty() {
        for (idx, layer) in sources.mod_layers.iter().enumerate() {
            if idx >= crate::util::multi_mod_manifest::MAX_MOD_LAYERS {
                break;
            }
            let key = if layer.storage_key.is_empty() {
                mod_key
            } else {
                &layer.storage_key
            };
            let label = (!layer.label.is_empty()).then(|| layer.label.clone());
            load(
                SlotOrigin::Mod(idx as u8),
                layer.rules_layer,
                label,
                &layer.bytes,
                Limits::MOD,
                &storage_root,
                key,
            );
        }
    } else if let Some(bytes) = sources.mod_module.as_deref() {
        load(
            SlotOrigin::Mod(0),
            Some(0),
            None,
            bytes,
            Limits::MOD,
            &storage_root,
            mod_key,
        );
    }
    let map_allowed = map_ui != MapUi::No;
    if let Some(bytes) = sources.map_module.as_deref() {
        if map_allowed {
            load(
                SlotOrigin::Map,
                None,
                None,
                bytes,
                Limits::MAP,
                &storage_root,
                &sources.map_storage_id,
            );
        } else {
            log::info!(
                target: "ext_module",
                "the mod's [VeraWasm] MapUI=no: the map's ui.wasm is not loaded"
            );
        }
    }
    if let Some(bytes) = copilot_bytes.as_deref() {
        let copilot_root = storage_root.join("copilots");
        load(
            SlotOrigin::Player,
            None,
            None,
            bytes,
            Limits::PLAYER,
            &copilot_root,
            copilot_storage_stem(copilot_file),
        );
    }
    let active_origins: Vec<SlotOrigin> = ui.slots.iter().map(|slot| slot.origin).collect();
    let player_loaded = active_origins.contains(&SlotOrigin::Player);
    let mod_layers: Vec<u8> = active_origins
        .iter()
        .filter_map(|origin| match origin {
            SlotOrigin::Mod(k) if *k > 0 => Some(*k),
            _ => None,
        })
        .collect();
    ui.local.set_active_origins(&active_origins);
    ui.tree.set_player(player_loaded.then_some(copilot_file));
    ui.tree.set_active_mod_layers(mod_layers);
    let map_layout = sources.map_layout.filter(|_| map_allowed);
    if let Some(layout) = map_layout.as_ref() {
        let gui = ctx.match_state.match_presentation.dialog_ui_mut().gui_mut();
        let problems = ui.tree.add_map_parts(gui, layout, map_ui, |name| {
            crate::app::presentation::layout_parts::command_named(name).is_some()
        });
        lines.extend(
            problems
                .into_iter()
                .map(|problem| (format!("[VeraUI] {problem}"), true)),
        );
    }
    if !ui.slots.is_empty() {
        let inputs = local_inputs(ctx);
        let runtime = ctx
            .match_state
            .sim_runtime
            .runtime()
            .expect("checked above");
        let rules_ini = scenario_rules_ini(ctx.process_assets, runtime);
        ui.rules_gate = rules_ini.map(reads::ClientRulesGate::from_ini);
        let view = ClientView {
            runtime,
            viewer,
            local: LocalFacts::default(),
            source: Source::Mod,
            rules_ini,
            rules_gate: None,
        };
        let mut out = CallOutput::default();
        let gui = ctx.match_state.match_presentation.dialog_ui_mut().gui_mut();
        ui.call_each(gui, &view, &inputs, &mut out, |module, host| {
            module.init(host)
        });
        lines.extend(out.lines);
        // `client_init` may only look names up and log (appendix 2.2):
        // nothing of it reaches the app.
        drop(out.effects);
    }
    if let Some(runtime) = ctx.match_state.sim_runtime.runtime() {
        let sim = &runtime.simulation;
        let type_id = |name: &str| sim.interner().get(name).map(|id| id.index());
        let names = status::Names {
            type_id: &type_id,
            vars: sim.ext_modules().vars(),
        };
        let map_status = sources.map_status.as_ref().filter(|_| map_allowed);
        for (origin, ini) in [
            (status::StatusOrigin::ModIni, sources.mod_status.as_ref()),
            (status::StatusOrigin::MapIni, map_status),
        ] {
            let Some(ini) = ini else {
                continue;
            };
            let problems = ui.status.add_ini(origin, ini, map_ui, &names);
            lines.extend(problems.into_iter().map(|problem| (problem, true)));
        }
    }
    ui.pending_lines = lines;
    if !ui.slots.is_empty() {
        // The simulation cannot see client modules: a match whose only
        // modules are `ui.wasm` still needs the `SimEvent`s forwarded.
        if let Some(runtime) = ctx
            .match_state
            .sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Presentation)
        {
            runtime.simulation.set_client_event_forwarding(true);
        }
    }
    if !ui.slots.is_empty()
        || map_layout.is_some()
        || !ui.status.is_empty()
        || !ui.pending_lines.is_empty()
    {
        ctx.match_state
            .match_presentation
            .effects_mut()
            .frame_cache_mut()
            .capture_status_amounts(ctx.match_state.sim_runtime, ui.status.has_templates());
        *ctx.match_state.ui_modules = Some(ui);
        rebind_game_keys(ctx.match_state.ui_modules, ctx.match_state.input);
    }
}

/// Drops the match's client modules and takes their nodes and the map's
/// `[VeraUI]` parts off the match's `Gui`: a new scenario or a restored save
/// (`reset_scenario_exit_runtime`) and [`install`]. A load in the middle of
/// a match keeps that `Gui`, so the nodes would outlive their modules.
pub fn drop_modules(
    ui_modules: &mut Option<UiModules>,
    sim_runtime: &SimHost,
    match_presentation: &mut MatchPresentationState,
) {
    let Some(old) = ui_modules.take() else {
        return;
    };
    match_presentation
        .effects_mut()
        .frame_cache_mut()
        .set_local_looks(sim_runtime, Default::default());
    match_presentation
        .effects_mut()
        .frame_cache_mut()
        .capture_status_amounts(sim_runtime, false);
    let gui = match_presentation.dialog_ui_mut().gui_mut();
    for slot in &old.slots {
        gui.remove_origin(slot.origin.gui_origin());
    }
    for origin in [
        tree::MOD_MODULE,
        tree::MAP_MODULE,
        tree::MAP_LAYOUT,
        tree::PLAYER_MODULE,
    ] {
        gui.remove_origin(origin);
    }
}

/// `wasm-storage/` in the user's VERA profile folder (RFC 10, "Storage").
fn storage_root(config: &Config) -> PathBuf {
    config
        .game_config()
        .map(|config| config.paths.wasm_storage_dir())
        .unwrap_or_else(|| PathBuf::from("wasm-storage"))
}

/// Takes the simulation's client outbox at a frame's tail and keeps it for
/// the next render frame; during catch-up, or without client modules, it is
/// dropped (RFC 11: notifications are suspended while catching up).
pub fn collect_sim_outbox(match_state: &mut PresentationMatchMut<'_>) {
    if match_state
        .ui_modules
        .as_ref()
        .is_none_or(|ui| ui.slots.is_empty())
    {
        return;
    }
    let catching_up = catching_up(match_state.as_view());
    let Some(outbox) = match_state.sim_runtime.take_client_outbox() else {
        return;
    };
    let Some(ui) = match_state.ui_modules.as_mut() else {
        return;
    };
    if catching_up {
        return;
    }
    ui.outbox.notifies.extend(outbox.notifies);
    ui.outbox.sim_events.extend(outbox.sim_events);
}

/// One render frame of the match's client modules (see the module docs,
/// "Frame order"). Nothing without modules or outside the battlefield.
/// Returns any `[VeraUI]` map button commands clicked this frame for the
/// `Layer::Entry` frame loop to run.
pub fn render_frame(
    ctx: &mut UiModuleCtx<'_>,
    call: FrameCall,
) -> Vec<crate::app::presentation::layout_parts::ButtonCommand> {
    if *ctx.frontend.screen != GameScreen::InGame {
        return Vec::new();
    }
    let home = ctx.match_state.sim_runtime.home_runtime().is_some();
    let Some(ui) = ctx.match_state.ui_modules.as_mut() else {
        return Vec::new();
    };
    let due = ui.turn.due(call, home);
    if !due && call == FrameCall::BeforeTick {
        return Vec::new();
    }
    // The animations step on the interface's clock, set on every pass so a
    // probe judges the picture by the frames due now (`paint::layers_key`).
    let now = ui.clock_ms();
    ui.tree.set_clock(now);
    // A page or another window can take the release of a held press.
    if !ctx.match_state.input.tactical_mouse().left_held() {
        ui.tree.cancel_pointer();
    }
    let pending = ctx
        .match_state
        .ui_modules
        .as_mut()
        .map(|ui| std::mem::take(&mut ui.pending_lines))
        .unwrap_or_default();
    post_lines(ctx, pending);
    if catching_up(ctx.match_state.as_view()) {
        if let Some(ui) = ctx.match_state.ui_modules.as_mut() {
            ui.started = false;
            ui.outbox = ClientOutbox::default();
            ui.local.clear_pending_orders();
            ui.last_render = None;
            ui.turn = FrameTurn::default();
        }
        return Vec::new();
    }
    if !due {
        return Vec::new();
    }
    let viewer = viewer(ctx.frontend, ctx.match_state.as_view());
    let inputs = local_inputs(ctx);
    let rules = crate::app::shell_rules::active_rules(
        ctx.frontend.rules_source,
        ctx.shell_rules,
        ctx.match_state.sim_runtime.rules(),
    );
    let selected = crate::app::input::dispatch::selected_in_order(
        ctx.match_state.input,
        ctx.match_state.sim_runtime,
        rules,
    );
    let playback = ctx.match_state.match_diagnostics.is_replay_playback();
    let now = Instant::now();
    let mut out = CallOutput::default();
    {
        // Client reads need the live world: the frame a lent tick publishes
        // holds no objects. The frame is due only with the world home
        // ([`FrameTurn`]).
        let (Some(ui), Some(runtime)) = (
            ctx.match_state.ui_modules.as_mut(),
            ctx.match_state.sim_runtime.home_runtime(),
        ) else {
            return Vec::new();
        };
        let gui = ctx.match_state.match_presentation.dialog_ui_mut().gui_mut();
        // The animations played once to their end say so before the modules
        // hear this frame's events.
        ui.tree.end_art(gui, &ui.pictures);
        if ui.slots.is_empty() {
            // Static map parts only: the tree's events have no reader, but
            // their buttons' commands run.
            ui.tree.clear_events();
            return take_map_part_commands(ctx.match_state.ui_modules);
        }
        let dt = ui
            .last_render
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32().min(1.0));
        ui.last_render = Some(now);
        let control_groups = if viewer.spectator {
            Vec::new()
        } else {
            let viewer_owner = crate::sim::ext_modules::decode_ref(viewer.house)
                .ok()
                .flatten()
                .and_then(|r| match r {
                    crate::sim::ext_modules::Ref::House(index) => {
                        runtime.simulation.houses().order().get(index).copied()
                    }
                    _ => None,
                });
            flatten_control_groups(
                &runtime.simulation.projected_control_groups(),
                runtime.simulation.entities(),
                viewer_owner,
            )
        };
        let view = ClientView {
            runtime,
            viewer,
            local: LocalFacts {
                selected: &selected,
                control_groups: &control_groups,
            },
            source: Source::Mod,
            rules_ini: scenario_rules_ini(ctx.process_assets, runtime),
            rules_gate: None,
        };
        ui.local.set_playback(playback);
        ui.run_frame(gui, &view, &inputs, &selected, dt, &mut out);
    }
    post_lines(ctx, out.lines);
    apply_effects(ctx, out.effects);
    let commands = take_map_part_commands(ctx.match_state.ui_modules);
    publish_local_looks(
        ctx.match_state.ui_modules,
        ctx.match_state.sim_runtime,
        ctx.match_state.match_presentation,
    );
    commands
}

/// Flattens `Simulation::projected_control_groups()` (indexed by keyboard
/// digit `0..=9`) into `(object, digit)` pairs for `LocalFacts::control_groups`,
/// keeping only objects owned by `viewer_owner` (matching player recall keys).
fn flatten_control_groups(
    slots: &[Vec<u64>; 10],
    entities: &crate::sim::entity_store::EntityStore,
    viewer_owner: Option<crate::sim::intern::InternedId>,
) -> Vec<(u64, i32)> {
    let Some(owner) = viewer_owner else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (digit, members) in slots.iter().enumerate() {
        for &id in members {
            if entities
                .get(id)
                .is_some_and(|entity| entity.owner() == owner)
            {
                out.push((id, digit as i32));
            }
        }
    }
    out
}

/// The decorations' `Tint`, `TintIntensity` and `HideAnchor` on their
/// objects (the map's only under `MapUI=full`), handed to the frames ([`crate::app::match_runtime::sim_host::SimHost::set_local_looks`]):
/// a later decoration's tint replaces an earlier one's on the same object.
/// Only when the decorations changed since the last frame.
fn publish_local_looks(
    ui_modules: &mut Option<UiModules>,
    sim_runtime: &SimHost,
    match_presentation: &mut MatchPresentationState,
) {
    let Some(ui) = ui_modules.as_mut() else {
        return;
    };
    match_presentation
        .effects_mut()
        .frame_cache_mut()
        .capture_status_amounts(sim_runtime, ui.status.has_templates());
    let revision = ui.tree.attached_revision();
    if ui.published_looks == Some(revision) {
        return;
    }
    ui.published_looks = Some(revision);
    let mut looks = crate::app::presentation::frame::LocalLooks::new();
    let map_may_restyle = ui.map_ui == MapUi::Full;
    for (decoration, attached) in ui.tree.attached() {
        let allow_restyle = match attached.restyle {
            tree::DecorationRestyle::Always => true,
            tree::DecorationRestyle::MapFull => map_may_restyle,
            tree::DecorationRestyle::Never => false,
        };
        if !allow_restyle {
            continue;
        }
        // An object reference (kind 0, neither house nor superweapon).
        let Ok(id) = u64::try_from(attached.anchor) else {
            continue;
        };
        if !decoration || id == 0 || attached.anchor >> 46 != 0 {
            continue;
        }
        let look = looks.entry(id).or_default();
        if let Some(rgb) = attached.tint {
            let color = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8];
            look.tint = Some((color, attached.intensity as f64 / 65536.0));
        }
        look.hidden |= attached.hide_anchor;
    }
    looks.retain(|_, look| look.tint.is_some() || look.hidden);
    match_presentation
        .effects_mut()
        .frame_cache_mut()
        .set_local_looks(sim_runtime, looks);
}

/// Collect the map's `[VeraUI]` buttons clicked this frame so the
/// `Layer::Entry` frame loop runs them as `veraui.ini` buttons do.
fn take_map_part_commands(
    ui_modules: &mut Option<UiModules>,
) -> Vec<crate::app::presentation::layout_parts::ButtonCommand> {
    let commands = ui_modules
        .as_mut()
        .map(|ui| ui.tree.take_commands())
        .unwrap_or_default();
    commands
        .into_iter()
        .filter_map(|name| crate::app::presentation::layout_parts::command_named(&name))
        .collect()
}

/// The modules' log lines and faults in the in-game console, as the
/// simulation modules' (`TriggerEffect::ExtModuleNotice`/`ExtModuleStopped`).
fn post_lines(ctx: &mut UiModuleCtx<'_>, lines: Vec<(String, bool)>) {
    if lines.is_empty() {
        return;
    }
    let name = crate::i18n::tr("VERA:ModuleSender");
    for (line, fault) in lines {
        let (body, color) = if fault {
            (
                crate::i18n::tr_fill("VERA:ModuleStopped", &[("reason", &line)]),
                [1.0, 0.4, 0.4],
            )
        } else {
            (line, [1.0, 0.8, 0.4])
        };
        let mut sounds = UiSounds::default();
        let mut msg_ctx = ctx.match_state.message_ctx(
            ctx.platform,
            ctx.renderer,
            ctx.diag,
            ctx.frontend,
            ctx.shell_rules,
            ctx.settings,
        );
        crate::app::input::messages::post_chat_line(&mut msg_ctx, &mut sounds, &name, &body, color);
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                ctx.frontend.rules_source,
                ctx.shell_rules,
                ctx.match_state.sim_runtime.rules(),
            ),
            ctx.process_assets.audio_catalog(),
            ctx.sfx_player,
            sounds,
        );
    }
}

/// Queued commands go through the local player's ordinary command path
/// (`input::commands::try_schedule_command`: replays and locks refuse them
/// there); the other effects are [`local::apply`]'s.
fn apply_effects(ctx: &mut UiModuleCtx<'_>, effects: LocalEffects) {
    local::apply(effects, ctx);
}

/// Pointer motion over the match, before the game sees it.
pub fn pointer_moved(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    ui_modules: &mut Option<UiModules>,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    match_presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) {
    let Some(ui) = ui_modules.as_mut() else {
        return;
    };
    let (x, y) = (input.cursor_x(), input.cursor_y());
    let cell = pointer_cell(
        platform,
        renderer,
        screen,
        input,
        sim_runtime,
        match_presentation,
        settings,
    );
    let gui = match_presentation.dialog_ui().gui();
    ui.tree.pointer_move(gui, x as i32, y as i32, cell);
}

/// Whether a node of the modules or the map holds the pointer
/// (`Draggable`): the pointer is that node's until the button comes up, so
/// nothing under it hovers and the view does not scroll.
pub fn holds_pointer(ui_modules: &Option<UiModules>) -> bool {
    ui_modules.as_ref().is_some_and(|ui| ui.tree.holds_pointer())
}

/// Whether a press where the pointer is would go to a node of the modules
/// or the map, not to the game: the game shows its arrow there.
pub fn pointer_over(
    ui_modules: &Option<UiModules>,
    match_presentation: &MatchPresentationState,
) -> bool {
    ui_modules
        .as_ref()
        .is_some_and(|ui| ui.tree.over_node(match_presentation.dialog_ui().gui()))
}

/// A left or right button edge over the match, before the game sees it.
/// True: the tree took it (a clickable or draggable node, a `Dismiss`, a
/// captured map click), and the game must not see it; a consumed press's
/// release is taken too.
pub fn pointer_button(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    ui_modules: &mut Option<UiModules>,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    match_presentation: &mut MatchPresentationState,
    settings: &RetailOptionsProfile,
    button: winit::event::MouseButton,
    pressed: bool,
) -> bool {
    let index: u8 = match button {
        winit::event::MouseButton::Left => 0,
        winit::event::MouseButton::Right => 1,
        _ => return false,
    };
    if ui_modules.is_none() {
        return false;
    }
    let (x, y) = (input.cursor_x(), input.cursor_y());
    let cell = pointer_cell(
        platform,
        renderer,
        screen,
        input,
        sim_runtime,
        match_presentation,
        settings,
    );
    let Some(ui) = ui_modules.as_mut() else {
        return false;
    };
    let gui = match_presentation.dialog_ui_mut().gui_mut();
    let bit = 1 << index;
    if !pressed {
        // A held button comes up wherever the release is.
        ui.tree.pointer_up(gui, x as i32, y as i32, index);
        let consumed = ui.consumed_buttons & bit != 0;
        ui.consumed_buttons &= !bit;
        return consumed;
    }
    let consumed = ui
        .tree
        .pointer_down(gui, x as i32, y as i32, index, cell);
    // Not left from a press whose release went elsewhere either.
    if consumed {
        ui.consumed_buttons |= bit;
    } else {
        ui.consumed_buttons &= !bit;
    }
    consumed
}

/// Esc in the match, before the game's own: true when it dismissed a
/// module's node (`Dismiss`).
pub fn key_escape(
    ui_modules: &mut Option<UiModules>,
    match_presentation: &MatchPresentationState,
) -> bool {
    let gui = match_presentation.dialog_ui().gui();
    ui_modules
        .as_mut()
        .is_some_and(|ui| ui.tree.key_escape(gui))
}

/// A key press the game did not use: the modules' hotkeys (game hotkeys
/// win, RFC 10). `key` is the key the bindings resolve (`hotkeys::
/// binding_logical_key`) and `modifiers` theirs, so a module hotkey reads the
/// key word a game binding would (`virtual key | Shift 0x100 | Ctrl 0x200 |
/// Alt 0x400`). True when a module hotkey fired.
pub fn key_unused(
    ui_modules: &mut Option<UiModules>,
    key: &winit::keyboard::Key,
    location: winit::keyboard::KeyLocation,
    modifiers: winit::keyboard::ModifiersState,
) -> bool {
    let Some(ui) = ui_modules.as_mut() else {
        return false;
    };
    let Some(virtual_key) = crate::app::input::hotkeys::logical_virtual_key(key, location) else {
        return false;
    };
    let encoded = virtual_key | crate::app::input::hotkeys::modifier_bits(modifiers);
    local::key_text(encoded).is_some_and(|text| ui.local.key_down(&text))
}

/// Tells the modules' hotkeys which keys the game's bindings hold: at the
/// match's start and whenever the player rebinds (game hotkeys win, RFC 10).
pub fn rebind_game_keys(ui_modules: &mut Option<UiModules>, input: &MatchInputState) {
    if let Some(ui) = ui_modules.as_mut() {
        ui.local
            .set_game_keys(input.hotkey_bindings().bound_keys(input.controller_keys()));
    }
}

#[cfg(all(test, any(tests_app_presentation_chrome, tests_app_presentation)))]
mod tests {
    use super::*;
    use crate::sim::vision_fixtures::FogStateFixtures;

    #[test]
    fn library_guest_roles_require_the_expected_callbacks() {
        use crate::util::mod_library::PackageKind::{Bot, Copilot};
        for (var, expected, other) in [
            ("VERA20K_VALIDATE_CLIENT_WASM", Copilot, Bot),
            ("VERA20K_VALIDATE_BOT_WASM", Bot, Copilot),
        ] {
            assert!(validate_library_guest(expected, b"\0asm\x01\0\0\0").is_err());
            if let Some(path) = std::env::var_os(var) {
                let bytes = std::fs::read(path).unwrap();
                validate_library_guest(expected, &bytes).unwrap();
                assert!(validate_library_guest(other, &bytes).is_err());
            }
        }
    }

    #[test]
    fn map_layout_sections_are_veraui_and_its_parts() {
        assert!(is_map_layout_section("VeraUI"));
        assert!(is_map_layout_section("VeraUI.Score"));
        assert!(is_map_layout_section("veraui.score"));
        assert!(!is_map_layout_section("VeraWasmUIPack"));
        assert!(!is_map_layout_section("VeraUIx"));
        assert!(!is_map_layout_section("Vera"));
    }

    /// A large battle's ticks take longer than their interval, so every pass
    /// finishes one, lends the next and draws beside it.
    #[test]
    fn modules_get_their_frame_between_ticks_lent_back_to_back() {
        use crate::app::match_runtime::sim_host::SimHost;
        use crate::sim::{runtime::SimRuntime, world::Simulation};

        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let home = |host: &SimHost| host.home_runtime().is_some();
        let mut turn = FrameTurn::default();
        for pass in 0..4 {
            let _ = host.take_job_result();
            assert_eq!(
                turn.due(FrameCall::BeforeTick, home(&host)),
                pass > 0,
                "each pass gives the frame the last picture left"
            );
            assert!(host.lend(Box::new(|_| Box::new(()))));
            assert!(!turn.due(FrameCall::BeforeTick, home(&host)));
            assert!(!turn.due(FrameCall::Picture, home(&host)));
        }
        // The last tick is back and none follows: its pass gives one frame,
        // not a second with its picture, and later pictures give their own.
        let _ = host.take_job_result();
        assert!(turn.due(FrameCall::BeforeTick, home(&host)));
        assert!(!turn.due(FrameCall::Picture, home(&host)));
        for _ in 0..2 {
            assert!(!turn.due(FrameCall::BeforeTick, home(&host)));
            assert!(turn.due(FrameCall::Picture, home(&host)));
        }
    }

    #[test]
    fn a_map_layout_and_storage_key_are_read_from_the_map() {
        use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};

        let directory = TestDirectory::new("map-ui-sections");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let map = IniFile::from_bytes(
            b"[Alpha\xe9]\nValue=1\n[VeraUI]\nParts=Score\n[VeraUI.Score]\nType=Text\n[VeraWasm]\nStorageId=my-map\n",
        )
        .unwrap();
        let bundled = crate::map::source::LoadedMapSource::Bundled {
            logical_name: "Isle.map".to_owned(),
            payload_len: 8,
            source_sha256: String::new(),
        };
        let sources = UiModuleSources::read(&assets, &map, &bundled);
        let layout = sources.map_layout.unwrap();
        assert_eq!(layout.section_names(), ["VeraUI", "VeraUI.Score"]);
        assert_eq!(sources.map_storage_id, "my-map");
        assert_eq!(map_file_name(&bundled), "Isle.map");
    }

    #[test]
    fn flatten_control_groups_maps_projected_digits_to_owned_object_pairs() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::world::intern_rule_type_ids;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC05);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").expect("Americans");
        let own_a = sim
            .spawn_object("MTNK", "Americans", 4, 4, 0, &rules)
            .unwrap();
        let own_b = sim
            .spawn_object("MTNK", "Americans", 6, 4, 0, &rules)
            .unwrap();
        let enemy = sim
            .spawn_object("MTNK", "Russians", 8, 4, 0, &rules)
            .unwrap();

        let mut slots: [Vec<u64>; 10] = std::array::from_fn(|_| Vec::new());
        slots[0].push(own_a);
        slots[1].extend([own_b, enemy]);
        assert_eq!(
            flatten_control_groups(&slots, sim.entities(), Some(owner)),
            vec![(own_a, 0), (own_b, 1)]
        );
        assert!(flatten_control_groups(&slots, sim.entities(), None).is_empty());
    }

    #[test]
    fn projected_control_groups_wire_live_digits_into_client_control_group_reads() {
        use crate::app::input::dispatch::schedule_control_group_assignment;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::intern_rule_type_ids;
        use vera20k_wasm_ext::property_id;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC06);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").expect("Americans");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let house_index = sim.houses().index_of(owner).expect("house index");
        let unit_zero = sim
            .spawn_object("MTNK", "Americans", 4, 4, 0, &rules)
            .unwrap();
        let unit_three = sim
            .spawn_object("MTNK", "Americans", 6, 4, 0, &rules)
            .unwrap();
        let unassigned = sim
            .spawn_object("MTNK", "Americans", 8, 4, 0, &rules)
            .unwrap();
        // Enemy unit carrying a stored Techno group (e.g. map Group= or captured unit)
        // must never report a player control-group digit.
        let enemy_grouped = sim
            .spawn_object("MTNK", "Russians", 10, 4, 0, &rules)
            .unwrap();
        let enemy_owner = sim.interner().get("Russians").expect("Russians");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(enemy_owner));
        schedule_control_group_assignment(&mut sim, "Russians", 2, vec![enemy_grouped]).unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        sim.fog_mut_for_test().reveal_cells_for_owner(
            owner,
            (0..32_u16).flat_map(|y| (0..32_u16).map(move |x| (x, y))),
        );
        schedule_control_group_assignment(&mut sim, "Americans", 0, vec![unit_zero]).unwrap();
        schedule_control_group_assignment(&mut sim, "Americans", 3, vec![unit_three]).unwrap();

        let control_groups =
            flatten_control_groups(&sim.projected_control_groups(), sim.entities(), Some(owner));
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let prop = property_id("ControlGroup").expect("ControlGroup prop");
        let view = ClientView {
            runtime: &runtime,
            viewer: Viewer {
                house: crate::sim::ext_modules::house_ref(house_index),
                spectator: false,
                sees_whole_map: false,
            },
            local: LocalFacts {
                selected: &[],
                control_groups: &control_groups,
            },
            source: Source::Mod,
            rules_ini: None,
            rules_gate: None,
        };
        assert_eq!(
            reads::get(&view, unit_zero as i64, prop).unwrap(),
            (0, vera20k_wasm_ext::Status::Ok)
        );
        assert_eq!(
            reads::get(&view, unit_three as i64, prop).unwrap(),
            (3, vera20k_wasm_ext::Status::Ok)
        );
        assert_eq!(
            reads::get(&view, unassigned as i64, prop).unwrap(),
            (-1, vera20k_wasm_ext::Status::Ok)
        );
        assert_eq!(
            reads::get(&view, enemy_grouped as i64, prop).unwrap(),
            (-1, vera20k_wasm_ext::Status::Ok)
        );
        // Even if a foreign object were passed in LocalFacts, client_reads refuses to leak it.
        let leaky_groups = [(enemy_grouped, 3)];
        let leaky_view = ClientView {
            local: LocalFacts {
                selected: &[],
                control_groups: &leaky_groups,
            },
            ..view
        };
        assert_eq!(
            reads::get(&leaky_view, enemy_grouped as i64, prop).unwrap(),
            (-1, vera20k_wasm_ext::Status::Ok)
        );
        // Spectators receive no control groups.
        let spectator_view = ClientView {
            viewer: Viewer {
                house: 0,
                spectator: true,
                sees_whole_map: true,
            },
            local: LocalFacts {
                selected: &[],
                control_groups: &[],
            },
            ..view
        };
        assert_eq!(
            reads::get(&spectator_view, unit_zero as i64, prop).unwrap(),
            (-1, vera20k_wasm_ext::Status::Ok)
        );
    }

    #[test]
    fn frame_host_serves_client_rules_get_without_sim_modules() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::intern_rule_type_ids;
        use vera20k_wasm_ext::Status;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nSpeed=4\nPrerequisite=GAWEAP\n\
             [Units]\n0=Russians,MTNK,256,8,8,0,Guard\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC07);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        assert!(sim.ext_modules().is_empty());
        let owner = sim.interner().get("Americans").expect("Americans");
        let house_index = sim.houses().index_of(owner).expect("house index");
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let gate = reads::ClientRulesGate::from_ini(&ini);
        let view = ClientView {
            runtime: &runtime,
            viewer: Viewer {
                house: crate::sim::ext_modules::house_ref(house_index),
                spectator: false,
                sees_whole_map: false,
            },
            local: LocalFacts::default(),
            source: Source::Mod,
            rules_ini: Some(&ini),
            rules_gate: Some(&gate),
        };
        let mut gui = Gui::new(64);
        let mut tree = UiTree::new();
        let pictures = crate::render::ui_pictures::UiPictures::default();
        let mut status = status::ModuleStatus::default();
        let mut local = LocalState::new();
        let dir =
            crate::assets::asset_manager::test_support::TestDirectory::new("frame-host-rules-get");
        let mut storage = Storage::open(dir.path(), "test");
        let mut effects = LocalEffects::default();
        let mut log = Vec::new();
        let inputs = LocalInputs {
            message_frame: 0,
            camera_cell: None,
            placement: None,
            placement_submits: (0, None),
        };
        let mut host = FrameHost {
            origin: SlotOrigin::Mod(0),
            source: Source::Mod,
            rules_layer: Some(0),
            map_ui: MapUi::Overlay,
            view: &view,
            inputs: &inputs,
            gui: &mut gui,
            tree: &mut tree,
            pictures: &pictures,
            status: &mut status,
            local: &mut local,
            storage: &mut storage,
            effects: &mut effects,
            log: &mut log,
        };
        use vera20k_wasm_ext::ClientHost;
        assert_eq!(
            host.rules_get("MTNK", "Prerequisite").unwrap(),
            (Some("GAWEAP".into()), Status::Ok)
        );
        assert_eq!(
            host.rules_get("Units", "0").unwrap(),
            (None, Status::Refused)
        );
    }

    #[test]
    fn player_copilot_source_is_isolated_from_mod_map_and_sim_messages() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::ext_modules::ModuleSource;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::intern_rule_type_ids;
        use vera20k_wasm_ext::client::node_kind;
        use vera20k_wasm_ext::{ClientHost, NAME_VARIABLE, Status, VarDecl, VarScope, Visibility};

        let ini = IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC08);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let mod_var = [VarDecl {
            name: "Score".to_owned(),
            scope: VarScope::Global,
            visibility: Visibility::Public,
            default: 7,
        }];
        sim.ext_modules_mut()
            .declare_vars(std::iter::once((ModuleSource::Mod, mod_var.as_slice())));
        let owner = sim.interner().get("Americans").expect("Americans");
        let house_index = sim.houses().index_of(owner).expect("house index");
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let mut gui = Gui::new(64);
        let mut tree = UiTree::new();
        let pictures = crate::render::ui_pictures::UiPictures::default();
        let mut status = status::ModuleStatus::default();
        let mut local = LocalState::new();
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new(
            "player-copilot-isolation",
        );
        let mut storage = Storage::open(&dir.path().join("copilots"), "autoplay");
        let mut effects = LocalEffects::default();
        let mut log = Vec::new();
        let inputs = LocalInputs {
            message_frame: 0,
            camera_cell: None,
            placement: None,
            placement_submits: (0, None),
        };
        let viewer = Viewer {
            house: crate::sim::ext_modules::house_ref(house_index),
            spectator: false,
            sees_whole_map: false,
        };

        // Mod creates a node; Player creates its own overlay node + decoration.
        let (mod_node, status_mod) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Full,
                node_kind::BUTTON,
                0,
                &[],
            )
            .unwrap();
        assert_eq!(status_mod, Status::Ok);
        tree.set_player(Some("test.wasm"));
        let (player_node, status_player) = tree
            .create(
                &mut gui,
                Source::Player,
                MapUi::No,
                node_kind::BUTTON,
                0,
                &[],
            )
            .unwrap();
        assert_eq!(status_player, Status::Ok);
        let (player_deco, status_deco) = tree
            .create(
                &mut gui,
                Source::Player,
                MapUi::Full,
                node_kind::DECORATION,
                0,
                &[],
            )
            .unwrap();
        assert_eq!(status_deco, Status::Ok);
        assert_ne!(player_deco, 0);

        let visible_prop = vera20k_wasm_ext::property_id("Visible").unwrap();
        // Player cannot mutate Mod's node even under MapUI=full.
        assert_eq!(
            tree.set(
                &mut gui,
                Source::Player,
                MapUi::Full,
                mod_node,
                visible_prop,
                0
            )
            .unwrap(),
            Status::Refused
        );
        // Mod cannot mutate or remove Player's node.
        assert_eq!(
            tree.set(
                &mut gui,
                Source::Mod,
                MapUi::Full,
                player_node,
                visible_prop,
                0
            )
            .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.remove(&mut gui, Source::Mod, MapUi::Full, player_node)
                .unwrap(),
            Status::Refused
        );
        // Player can mutate its own node, and its decoration never restyles.
        assert_eq!(
            tree.set(
                &mut gui,
                Source::Player,
                MapUi::No,
                player_node,
                visible_prop,
                0
            )
            .unwrap(),
            Status::Ok
        );
        let attached = tree.attached();
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].1.restyle, tree::DecorationRestyle::Never);

        // Player co-pilot clicks and captured map clicks never grant input-order exemptions.
        let player_click = ClientEvent {
            kind: vera20k_wasm_ext::client::client_event::CLICK,
            source: Source::Mod,
            reference: player_node,
            id: -1,
            value: -1,
            data: Vec::new(),
        };
        assert!(!tree.module_input(Source::Player, &player_click));
        assert!(!tree.module_input(Source::Mod, &player_click));
        assert!(!tree.module_input(Source::Map, &player_click));

        let view = ClientView {
            runtime: &runtime,
            viewer,
            local: LocalFacts::default(),
            source: Source::Player,
            rules_ini: Some(&ini),
            rules_gate: None,
        };
        let mut host = FrameHost {
            origin: SlotOrigin::Player,
            source: Source::Player,
            rules_layer: None,
            map_ui: MapUi::Full,
            view: &view,
            inputs: &inputs,
            gui: &mut gui,
            tree: &mut tree,
            pictures: &pictures,
            status: &mut status,
            local: &mut local,
            storage: &mut storage,
            effects: &mut effects,
            log: &mut log,
        };
        // No paired sim module -> client_send_message is always Refused.
        assert_eq!(host.send_message(b"ping").unwrap(), Status::Refused);
        assert!(host.effects.commands.is_empty());
        // Qualified mod.* variable resolves; unqualified name is NotFound.
        assert_eq!(
            host.lookup(NAME_VARIABLE, "Score").unwrap(),
            (-1, Status::NotFound)
        );
        let (var_id, var_status) = host.lookup(NAME_VARIABLE, "mod.Score").unwrap();
        assert_eq!(var_status, Status::Ok);
        assert!(var_id >= 1000);
        // Player status templates cannot hide native health bars even under MapUI=full,
        // and are capped at 8 templates so they cannot starve mod/map status slots.
        assert_eq!(
            host.status_template(
                "Name=CopilotStatus\nHideNative=HealthBars\nElement1=Number,0,0,Health,#FFFFFF\n"
            )
            .unwrap(),
            Status::Refused
        );
        assert_eq!(host.status.hidden(), 0);
        for i in 0..8 {
            assert_eq!(
                host.status_template(&format!("Name=Cp{i}\nElement1=Number,0,0,Health,#FFFFFF\n"))
                    .unwrap(),
                Status::Ok
            );
        }
        assert_eq!(
            host.status_template("Name=Cp8\nElement1=Number,0,0,Health,#FFFFFF\n")
                .unwrap(),
            Status::Refused
        );
        // Budget is always CLIENT_FRAME_BUDGET regardless of mod overrides.
        let custom = WasmPolicy::read(
            &IniFile::from_str("[VeraWasm]\nUIBudget=50000\nMapUIBudget=30000\n"),
            0,
        )
        .unwrap();
        assert_eq!(
            custom.ui_budget_of(Source::Player),
            vera20k_wasm_ext::client::CLIENT_FRAME_BUDGET
        );
    }

    #[test]
    fn player_copilot_never_bypasses_automation_allowed_or_rate_limits() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::intern_rule_type_ids;
        use vera20k_wasm_ext::client::{
            CLIENT_CURSOR, REF_KIND_CLIENT_GLOBAL, client_event, node_kind,
        };
        use vera20k_wasm_ext::{ActionParams, Order, Status, client::client_action};

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC09);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").expect("Americans");
        let house_index = sim.houses().index_of(owner).expect("house index");
        let unit = sim
            .spawn_object("MTNK", "Americans", 4, 4, 0, &rules)
            .unwrap();
        let runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let view = ClientView {
            runtime: &runtime,
            viewer: Viewer {
                house: crate::sim::ext_modules::house_ref(house_index),
                spectator: false,
                sees_whole_map: false,
            },
            local: LocalFacts::default(),
            source: Source::Player,
            rules_ini: Some(&ini),
            rules_gate: None,
        };

        let mut gui = Gui::new(64);
        let mut tree = UiTree::new();
        tree.set_player(Some("test.wasm"));
        let (player_btn, _) = tree
            .create(
                &mut gui,
                Source::Player,
                MapUi::Full,
                node_kind::BUTTON,
                0,
                &[],
            )
            .unwrap();
        let (mod_btn, _) = tree
            .create(
                &mut gui,
                Source::Mod,
                MapUi::Full,
                node_kind::BUTTON,
                0,
                &[],
            )
            .unwrap();
        let cursor_ref = (REF_KIND_CLIENT_GLOBAL << 48) | CLIENT_CURSOR;
        let capture_prop = vera20k_wasm_ext::property_id("CaptureMapClick").unwrap();
        assert_eq!(
            tree.set(&mut gui, Source::Player, MapUi::Full, cursor_ref, capture_prop, 1)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.set(
                &mut gui,
                Source::Mod,
                MapUi::Full,
                cursor_ref,
                capture_prop,
                1
            )
            .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.get(&gui, Source::Player, cursor_ref, capture_prop)
                .unwrap(),
            (0, Status::Ok)
        );
        assert_eq!(
            tree.get(&gui, Source::Mod, cursor_ref, capture_prop).unwrap(),
            (1, Status::Ok)
        );

        let player_click = ClientEvent {
            kind: client_event::CLICK,
            source: Source::Mod,
            reference: player_btn,
            id: -1,
            value: -1,
            data: Vec::new(),
        };
        let mod_click = ClientEvent {
            kind: client_event::CLICK,
            source: Source::Mod,
            reference: mod_btn,
            id: -1,
            value: -1,
            data: Vec::new(),
        };
        let map_click = ClientEvent {
            kind: client_event::MAP_CLICK,
            source: Source::Mod,
            reference: 0,
            id: -1,
            value: 0,
            data: Vec::new(),
        };
        // Player co-pilots never earn input-order clicks (neither own button nor CaptureMapClick).
        assert!(!tree.module_input(Source::Player, &player_click));
        assert!(!tree.module_input(Source::Player, &map_click));
        // Shared mod modules keep their RFC 0.3.0 input-order grant.
        assert!(tree.module_input(Source::Mod, &mod_click));
        assert!(tree.module_input(Source::Mod, &map_click));

        let mut local = LocalState::new();
        let mut effects = LocalEffects::default();
        assert_eq!(
            local
                .action(
                    &mut effects,
                    &view,
                    Source::Player,
                    client_action::REGISTER_HOTKEY,
                    0,
                    &ActionParams::default(),
                    "cp_key",
                    b"Ctrl+Alt+K",
                )
                .unwrap(),
            Status::Ok
        );
        let hotkey_event = ClientEvent {
            kind: client_event::HOTKEY,
            source: Source::Mod,
            reference: 0,
            id: 0,
            value: 0,
            data: Vec::new(),
        };

        let stop_order = Order {
            kind: 2,
            target: 0,
            value: 0,
            units: vec![unit as i64],
        };

        // Even with clicks + hotkey events supplied, Source::Player gets zero input-order bypass
        // when AutomationAllowed == false.
        local.begin_input(
            Source::Player,
            &[hotkey_event.clone(), player_click, map_click],
            2,
        );
        assert_eq!(
            local
                .send_order(&mut effects, &view, Source::Player, false, &stop_order)
                .unwrap(),
            Status::Refused
        );
        assert!(effects.commands.is_empty());

        // When AutomationAllowed == true, Source::Player can send one order, then hits the
        // 15-frame per-unit rate limit immediately (no input-order bypass).
        assert_eq!(
            local
                .send_order(&mut effects, &view, Source::Player, true, &stop_order)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(effects.commands.len(), 1);
        assert_eq!(
            local
                .send_order(&mut effects, &view, Source::Player, true, &stop_order)
                .unwrap(),
            Status::Refused
        );
        assert_eq!(effects.commands.len(), 1);
        local.end_input();

        // Meanwhile Source::Mod still gets one input-order grant when AutomationAllowed == false.
        let mod_view = ClientView {
            source: Source::Mod,
            ..view
        };
        local.begin_input(Source::Mod, &[mod_click], 1);
        assert_eq!(
            local
                .send_order(&mut effects, &mod_view, Source::Mod, false, &stop_order)
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            local
                .send_order(&mut effects, &mod_view, Source::Mod, false, &stop_order)
                .unwrap(),
            Status::Refused
        );
        local.end_input();
    }

    #[test]
    fn client_send_order_rejects_unseen_object_targets_as_gone() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::intern_rule_type_ids;
        use vera20k_wasm_ext::{Order, Status};

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=4\n\
             [BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=600\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xC0A);
        intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner().get("Americans").expect("Americans");
        let house_index = sim.houses().index_of(owner).expect("house index");

        let own_unit = sim
            .spawn_object("MTNK", "Americans", 4, 4, 0, &rules)
            .unwrap();
        let visible_enemy = sim
            .spawn_object("MTNK", "Russians", 6, 4, 0, &rules)
            .unwrap();
        let shrouded_enemy = sim
            .spawn_object("MTNK", "Russians", 24, 24, 0, &rules)
            .unwrap();
        let cloaked_enemy = sim
            .spawn_object("MTNK", "Russians", 8, 4, 0, &rules)
            .unwrap();
        let mut cloak = CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test()
            .install_cloak_record(cloaked_enemy, cloak);

        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        sim.fog_mut_for_test().reveal_cells_for_owner(
            owner,
            (0..12_u16).flat_map(|y| (0..12_u16).map(move |x| (x, y))),
        );

        let mut runtime = SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        };
        let viewer = Viewer {
            house: crate::sim::ext_modules::house_ref(house_index),
            spectator: false,
            sees_whole_map: false,
        };
        let mut local = LocalState::new();
        let mut effects = LocalEffects::default();
        let missing_enemy = 999_999_u64;

        {
            let view = ClientView {
                runtime: &runtime,
                viewer,
                local: LocalFacts::default(),
                source: Source::Player,
                rules_ini: Some(&ini),
                rules_gate: None,
            };

            // Every object-targeted order kind (MoveToObject=1, Attack=3, Guard=5,
            // CaptureBuilding=17, PlantC4=18, Enter=25) returns Gone identically for
            // shrouded, cloaked, and nonexistent targets — closing both shroud/cloak
            // targeting and the liveness oracle.
            for kind in [1, 3, 5, 17, 18, 25] {
                for target in [shrouded_enemy, cloaked_enemy, missing_enemy] {
                    let order = Order {
                        kind,
                        target: target as i64,
                        value: 0,
                        units: vec![own_unit as i64],
                    };
                    assert_eq!(
                        local
                            .send_order(&mut effects, &view, Source::Player, true, &order)
                            .unwrap(),
                        Status::Gone,
                        "kind={kind} target={target} must be rejected as Gone"
                    );
                }
            }
            assert!(effects.commands.is_empty());

            // Visible enemy target is accepted (and rate-limit wasn't consumed by Gone refusals).
            let attack_visible = Order {
                kind: 3,
                target: visible_enemy as i64,
                value: 0,
                units: vec![own_unit as i64],
            };
            assert_eq!(
                local
                    .send_order(&mut effects, &view, Source::Player, true, &attack_visible)
                    .unwrap(),
                Status::Ok
            );
            assert_eq!(effects.commands.len(), 1);

            // Guard with no target (target = 0) still succeeds for a fresh LocalState.
            let mut guard_local = LocalState::new();
            let guard_none = Order {
                kind: 5,
                target: 0,
                value: 0,
                units: vec![own_unit as i64],
            };
            assert_eq!(
                guard_local
                    .send_order(&mut effects, &view, Source::Player, true, &guard_none)
                    .unwrap(),
                Status::Ok
            );
        }

        // Under FogOfWar, an explored enemy with no active sight is also rejected as Gone.
        runtime
            .simulation
            .session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        let fog_view = ClientView {
            runtime: &runtime,
            viewer,
            local: LocalFacts::default(),
            source: Source::Player,
            rules_ini: Some(&ini),
            rules_gate: None,
        };
        let mut fog_local = LocalState::new();
        let mut fog_effects = LocalEffects::default();
        let attack_fogged = Order {
            kind: 3,
            target: visible_enemy as i64,
            value: 0,
            units: vec![own_unit as i64],
        };
        assert_eq!(
            fog_local
                .send_order(
                    &mut fog_effects,
                    &fog_view,
                    Source::Player,
                    true,
                    &attack_fogged
                )
                .unwrap(),
            Status::Gone
        );
        assert!(fog_effects.commands.is_empty());
    }

    #[test]
    fn copilot_session_gate_allows_only_offline_playing_sessions() {
        use crate::app::match_runtime::session::SessionMode;

        // Offline playing sessions with Allow Automation on load a co-pilot.
        for mode in [SessionMode::Skirmish, SessionMode::Campaign] {
            assert!(copilot_session_allowed(true, mode, false, false, false, false, false));
            // Without the permission it could only show controls that do nothing.
            assert!(!copilot_session_allowed(false, mode, false, false, false, false, false));
            // Any lockstep, live network, watching, replay, or spectator/observer flag blocks it.
            assert!(!copilot_session_allowed(true, mode, true, false, false, false, false));
            assert!(!copilot_session_allowed(true, mode, false, true, false, false, false));
            assert!(!copilot_session_allowed(true, mode, false, false, true, false, false));
            assert!(!copilot_session_allowed(true, mode, false, false, false, true, false));
            assert!(!copilot_session_allowed(true, mode, false, false, false, false, true));
        }
        // Online / LAN / WOL (including Quick Match) and Other sessions never allow co-pilots.
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            assert!(!copilot_session_allowed(true, mode, false, false, false, false, false));
            assert!(!copilot_session_allowed(true, mode, true, true, false, false, false));
        }
    }

    #[test]
    fn load_copilot_bytes_handles_stale_missing_and_valid_files_cleanly() {
        let dir = crate::assets::asset_manager::test_support::TestDirectory::new(
            "copilot-stale-missing",
        );
        let copilots = dir.path().join("Copilots");
        std::fs::create_dir_all(&copilots).unwrap();
        std::fs::write(copilots.join("custom.wasm"), b"\0asm\x01\0\0\0").unwrap();
        std::fs::create_dir_all(copilots.join("bad_dir.wasm")).unwrap();

        // Missing pre-#6561 autoplay_copilot.wasm produces no chat error spam unless asked to.
        let mut lines = Vec::new();
        assert_eq!(
            load_copilot_bytes(
                "autoplay_copilot.wasm",
                Some(vec![copilots.clone()]),
                false,
                &mut lines,
            ),
            None
        );
        assert!(lines.is_empty());

        // Missing Copilots folder config also stays quiet.
        assert_eq!(
            load_copilot_bytes("autoplay_copilot.wasm", None, false, &mut lines),
            None
        );
        assert!(lines.is_empty());

        // With `report_missing`, a missing file reports an error notice.
        assert_eq!(
            load_copilot_bytes(
                "autoplay_copilot.wasm",
                Some(vec![copilots.clone()]),
                true,
                &mut lines,
            ),
            None
        );
        assert_eq!(lines.len(), 1);
        assert!(lines[0].1);

        // An actually installed file still loads cleanly (RFC 0.6.7).
        lines.clear();
        assert_eq!(
            load_copilot_bytes(
                "custom.wasm",
                Some(vec![copilots.clone()]),
                false,
                &mut lines,
            ),
            Some(b"\0asm\x01\0\0\0".to_vec())
        );
        assert!(lines.is_empty());

        // An existing invalid entry (directory instead of regular file) still reports an error.
        assert_eq!(
            load_copilot_bytes(
                "bad_dir.wasm",
                Some(vec![copilots.clone()]),
                false,
                &mut lines,
            ),
            None
        );
        assert_eq!(lines.len(), 1);
        assert!(lines[0].1);

        // Empty selection is always a quiet no-op.
        lines.clear();
        assert_eq!(
            load_copilot_bytes("", Some(vec![copilots]), true, &mut lines),
            None
        );
        assert!(lines.is_empty());
    }

    #[test]
    fn copilot_storage_stem_handles_ascii_uppercase_and_multibyte_utf8() {
        assert_eq!(copilot_storage_stem("autoplay_copilot.wasm"), "autoplay_copilot");
        assert_eq!(copilot_storage_stem("Helper.WASM"), "Helper");
        assert_eq!(copilot_storage_stem("中文.wasm"), "中文");
        assert_eq!(copilot_storage_stem(".wasm"), "");
        assert_eq!(copilot_storage_stem("short"), "short");
        assert_eq!(copilot_storage_stem("日本語"), "日本語");
        assert_eq!(copilot_storage_stem("äbcde"), "äbcde");
    }

    #[test]
    fn multi_mod_slot_origins_isolate_nodes_messages_and_faults() {
        use vera20k_wasm_ext::Status;
        use vera20k_wasm_ext::client::node_kind;
        let mut gui = Gui::new(256);
        let mut tree = UiTree::new();
        let mut local = LocalState::new();
        let m0 = SlotOrigin::Mod(0);
        let m1 = SlotOrigin::Mod(1);
        assert_eq!(m0.abi_source(), Source::Mod);
        assert_eq!(m1.abi_source(), Source::Mod);
        assert_eq!(m0.gui_origin(), tree::MOD_MODULE);
        assert_eq!(m1.gui_origin(), vera20k_gui::Origin::External(101));
        assert_eq!(m0.message_wire_source(Some(0)), Some(0));
        assert_eq!(m0.message_wire_source(Some(1)), Some(129));
        assert_eq!(m0.message_wire_source(None), None);
        assert_eq!(m1.message_wire_source(Some(1)), Some(129));
        assert_eq!(SlotOrigin::Map.message_wire_source(None), Some(1));
        assert_eq!(SlotOrigin::Player.message_wire_source(None), None);

        let (h0, s0) = tree
            .create_for_origin(&mut gui, m0, MapUi::Full, node_kind::BUTTON, 0, &[])
            .unwrap();
        let (h1, s1) = tree
            .create_for_origin(&mut gui, m1, MapUi::Full, node_kind::BUTTON, 0, &[])
            .unwrap();
        assert_eq!(s0, Status::Ok);
        assert_eq!(s1, Status::Ok);
        assert_ne!(h0, h1);

        // Removing layer 0 leaves layer 1's node intact.
        tree.remove_origin_slot(&mut gui, m0);
        let x_prop = vera20k_wasm_ext::property_id("X").unwrap();
        assert_eq!(
            tree.get_with_origin(&gui, m1, h1, x_prop, None).unwrap().1,
            Status::Ok
        );
        assert_eq!(
            tree.get_with_origin(&gui, m1, h0, x_prop, None).unwrap().1,
            Status::Gone
        );

        // Separate message wire sources & rate limits.
        local.set_active_origins(&[m0, m1]);
        let viewer = Viewer {
            house: 1,
            spectator: false,
            sees_whole_map: false,
        };
        let mut effects = LocalEffects::default();
        assert_eq!(
            local.message_for_origin(&mut effects, viewer, 1, m0, Some(0), b"a"),
            Status::Ok
        );
        // Mod(0) paired with rules_layer=Some(1) routes wire source 129 (decoupled from UI slot index).
        assert_eq!(
            local.message_for_origin(&mut effects, viewer, 1, m0, Some(1), b"b"),
            Status::Ok
        );
        // Mod(1) with no paired rules.wasm refuses messages cleanly.
        assert_eq!(
            local.message_for_origin(&mut effects, viewer, 1, m1, None, b"c"),
            Status::Refused
        );
        assert_eq!(effects.commands.len(), 2);
        assert!(matches!(
            &effects.commands[0].command,
            crate::sim::command::Command::ModuleMessage { source: 0, data } if data == b"a"
        ));
        assert!(matches!(
            &effects.commands[1].command,
            crate::sim::command::Command::ModuleMessage { source: 129, data } if data == b"b"
        ));

        // Re-create layer 0 and verify find_for_origin, set_bytes_for_origin(Name),
        // and MAP_CLICK capture/delivery for ModLayer(1).
        let name_prop = vera20k_wasm_ext::property_id("Name").unwrap();
        let (h0, _) = tree
            .create_for_origin(&mut gui, m0, MapUi::Full, node_kind::BUTTON, 0, &[])
            .unwrap();
        tree.set_active_mod_layers(vec![1]);
        // Layer 0 cannot name layer 1's node; layer 1 can name its own.
        assert_eq!(
            tree.set_bytes_for_origin(&mut gui, m0, MapUi::Full, h1, name_prop, b"shared")
                .unwrap(),
            Status::Refused
        );
        assert_eq!(
            tree.set_bytes_for_origin(&mut gui, m1, MapUi::Full, h1, name_prop, b"shared")
                .unwrap(),
            Status::Ok
        );
        assert_eq!(
            tree.set_bytes_for_origin(&mut gui, m0, MapUi::Full, h0, name_prop, b"shared")
                .unwrap(),
            Status::Ok
        );
        assert_eq!(tree.find_for_origin(&gui, m0, "shared"), (h0, Status::Ok));
        assert_eq!(tree.find_for_origin(&gui, m1, "shared"), (h1, Status::Ok));
        let capture_prop = vera20k_wasm_ext::property_id("CaptureMapClick").unwrap();
        let cursor_ref = (vera20k_wasm_ext::client::REF_KIND_CLIENT_GLOBAL << 48)
            | vera20k_wasm_ext::client::CLIENT_CURSOR;
        assert_eq!(
            tree.set_with_origin(
                &mut gui,
                m1,
                MapUi::Full,
                cursor_ref,
                capture_prop,
                1,
                None,
            )
            .unwrap(),
            Status::Ok
        );
        assert!(tree.pointer_down(&mut gui, 10, 10, 0, Some((1, 2))));
        let evs = tree.take_events_by_origin();
        assert!(
            evs.get(&m1)
                .is_some_and(|list| list.iter().any(|e| e.kind == vera20k_wasm_ext::client::client_event::MAP_CLICK))
        );
    }

    #[test]
    fn ui_module_sources_read_loads_nested_vera_multimod_layers_via_asset_manager() {
        use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};

        let base = TestDirectory::new("ui-multimod-base");
        let staged = TestDirectory::new("ui-multimod-staged");
        let manifest_dir = staged.path().join(crate::util::multi_mod_manifest::DIR_NAME);
        std::fs::create_dir_all(&manifest_dir).unwrap();
        std::fs::write(manifest_dir.join("00-ui.wasm"), b"ui-zero").unwrap();
        std::fs::write(manifest_dir.join("01-ui.wasm"), b"ui-one").unwrap();
        let manifest = crate::util::multi_mod_manifest::WasmOrderManifest {
            rules: Vec::new(),
            ui: vec![
                crate::util::multi_mod_manifest::WasmLayerEntry {
                    relative_path: "vera-multimod/00-ui.wasm".into(),
                    label: "ModA".into(),
                    storage_key: "ModA".into(),
                    rules_layer: Some(0),
                },
                crate::util::multi_mod_manifest::WasmLayerEntry {
                    relative_path: "vera-multimod/01-ui.wasm".into(),
                    label: "ModB".into(),
                    storage_key: "ModB".into(),
                    rules_layer: Some(1),
                },
            ],
        };
        std::fs::write(
            staged.path().join(crate::util::multi_mod_manifest::WASM_MANIFEST),
            manifest.encode(),
        )
        .unwrap();

        let assets = AssetManager::from_loose_roots_with_mod_for_test(base.path(), staged.path());
        let empty = IniFile::empty();
        let map_source = crate::map::source::LoadedMapSource::Bundled {
            logical_name: "test.map".to_owned(),
            payload_len: 0,
            source_sha256: String::new(),
        };
        let sources = UiModuleSources::read(&assets, &empty, &map_source);
        assert!(sources.problems.is_empty(), "{:?}", sources.problems);
        assert_eq!(sources.mod_layers.len(), 2);
        assert_eq!(&*sources.mod_layers[0].bytes, b"ui-zero");
        assert_eq!(sources.mod_layers[0].rules_layer, Some(0));
        assert_eq!(&*sources.mod_layers[1].bytes, b"ui-one");
        assert_eq!(sources.mod_layers[1].rules_layer, Some(1));
    }
}
