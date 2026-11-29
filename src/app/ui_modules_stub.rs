//! The client modules when `ui-modules` is off (the map-picture helper, whose
//! binary must not link the WebAssembly engine): the same surface the rest of
//! the client calls, drawing and reading nothing.
//!
//! Nothing here runs in a normal build: `ui-modules` is on by default, and the
//! menus, matches and saves use the real module host. A helper loads a map and
//! draws one picture, so a mod's or map's `ui.wasm` has nothing to attach to.

use vera20k_gui::Gui;

use crate::app::AppState;
use crate::app::match_runtime::state::MatchState;
use crate::assets::asset_manager::AssetManager;
use crate::map::source::LoadedMapSource;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::rules::ini_parser::IniFile;

/// What a scenario says of its client modules; the helper installs none.
#[derive(Default)]
pub(crate) struct UiModuleSources {
    /// Why a module was left out; none when nothing was read.
    pub(crate) problems: Vec<String>,
}

impl UiModuleSources {
    pub(crate) fn read(
        _assets: &AssetManager,
        _map: &IniFile,
        _map_source: &LoadedMapSource,
    ) -> Self {
        Self::default()
    }

    pub(crate) fn read_restored(
        _assets: &AssetManager,
        _map_source: &LoadedMapSource,
        _ra2_dir: Option<&std::path::Path>,
        _launch_dir: Option<&std::path::Path>,
    ) -> Self {
        Self::default()
    }
}

/// The match's client modules; never built without `ui-modules`.
pub(crate) struct UiModules {
    pub(crate) status: status::Status,
}

impl UiModules {
    pub(crate) fn item_tooltip(
        &self,
        _grid: vera20k_gui::NodeId,
        _type_name: &str,
    ) -> Option<String> {
        None
    }

    pub(crate) fn picture_texture(&self) -> Option<&crate::render::batch::BatchTexture> {
        None
    }
}

pub(crate) mod status {
    pub(crate) mod hide {
        pub(crate) const HEALTH_BARS: u8 = 1;
        pub(crate) const PIPS: u8 = 2;
        pub(crate) const MARKS: u8 = 4;
        pub(crate) const GROUPS: u8 = 8;
    }

    #[derive(Default)]
    pub(crate) struct Status;

    impl Status {
        pub(crate) fn hidden(&self) -> u8 {
            0
        }
    }
}

pub(crate) mod field {
    use crate::app::presentation::frame::PresentationFrame;
    use crate::app::presentation::ui_overlays::StatusViewport;
    use crate::render::batch::SpriteInstance;
    use crate::render::bit_font::BitFont;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::intern::InternedId;
    use crate::sim::world::Simulation;

    use super::UiModules;

    #[derive(Default)]
    pub(crate) struct FieldInstances {
        pub(crate) fills: Vec<SpriteInstance>,
        pub(crate) pictures: Vec<SpriteInstance>,
        pub(crate) text: Vec<SpriteInstance>,
    }

    pub(crate) struct FieldView<'a> {
        pub(crate) sim: &'a Simulation,
        pub(crate) frame: &'a PresentationFrame,
        pub(crate) unit_motion: &'a crate::app::presentation::unit_motion::UnitMotion,
        pub(crate) rules: Option<&'a RuleSet>,
        pub(crate) player: Option<InternedId>,
        pub(crate) hovered: Option<u64>,
        pub(crate) viewport: StatusViewport,
    }

    pub(crate) fn build(_ui: &UiModules, _view: &FieldView<'_>, _font: &BitFont) -> FieldInstances {
        FieldInstances::default()
    }

    pub(crate) fn radar_markers(
        _ui: &UiModules,
        _object_cell: impl Fn(u64) -> Option<(u16, u16)>,
    ) -> Vec<((u16, u16), [f32; 3])> {
        Vec::new()
    }
}

pub(crate) mod paint {
    use crate::app::AppState;
    use crate::app::match_runtime::state::MatchState;
    use crate::app::renderer_state::RendererState;
    use crate::render::batch::{InstanceBufferPool, RecordedUploads};
    use vera20k_gui::Gui;

    use super::UiModules;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum ModuleLayer {
        Panels,
        Overlay,
    }

    pub(crate) fn build(_state: &mut AppState) {}

    pub(crate) fn upload(_ui: &UiModules, _pool: &mut RecordedUploads<'_>) {}

    pub(crate) fn draw<'a>(
        _pass: &mut wgpu::RenderPass<'a>,
        _renderer: &'a RendererState,
        _match_state: &'a MatchState,
        _pool: &'a InstanceBufferPool,
        _layer: ModuleLayer,
    ) {
    }

    pub(crate) fn layers_key(_gui: &Gui, _ui: &UiModules) -> ((usize, u64), u64, u64) {
        ((0, 0), 0, 0)
    }
}

pub(crate) fn install(_state: &mut AppState, _sources: UiModuleSources) {}

pub(crate) fn drop_modules(match_state: &mut MatchState) {
    match_state.ui_modules = None;
}

pub(crate) fn collect_sim_outbox(_match_state: &mut MatchState) {}

pub(crate) fn render_frame(_state: &mut AppState) {}

pub(crate) fn pointer_moved(_state: &mut AppState) {}

pub(crate) fn pointer_button(
    _state: &mut AppState,
    _button: winit::event::MouseButton,
    _pressed: bool,
) -> bool {
    false
}

pub(crate) fn key_escape(_state: &mut AppState) -> bool {
    false
}

pub(crate) fn key_unused(
    _state: &mut AppState,
    _key: &winit::keyboard::Key,
    _location: winit::keyboard::KeyLocation,
    _modifiers: winit::keyboard::ModifiersState,
) -> bool {
    false
}

pub(crate) fn rebind_game_keys(_match_state: &mut MatchState) {}