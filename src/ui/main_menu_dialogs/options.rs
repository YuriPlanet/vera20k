//! Retained model for the launcher Options dialog `0xD5` and VERA's settings.
//!
//! Every setting is one row of [`ROWS`]: its control, the page it sits on,
//! its caption and its status help. The `shell` child builds a page's nodes
//! from those rows, keeps them in step with [`LauncherOptionsValues`] and
//! turns what the player does into ordered effects; the app paints the nodes
//! with the shared widget painter. The model owns no profile, filesystem,
//! audio device, window or child-dialog callback.

pub mod shell;

use crate::ui::shell::page::PageCue;
use std::ops::{Index, IndexMut};

/// gamemd-derived: launcher owner `OptionsClass__ShowLauncherDialog @
/// 0x0055FC80` and its primary-proc slice `0x0055FDB0..0x0056047A` bind the
/// RT_DIALOG `0xD5` controls to these launcher-local CSF keys/fallbacks. The
/// template's slider captions (`GUI:HigherDetail`, `GUI:Harder`,
/// `GUI:Faster`) never show: the init renames them by position. The combo's
/// own caption, `GUI:SetResolution`, left with the resolution list: the combo
/// is VERA's [`Zoom`] list now. The last four are captions `0xD5` itself never
/// shows: the in-game menu's Back and Game Controls page, and the Yes and No
/// beside the boxes of VERA's Esc menu.
pub const LAUNCHER_LABEL_SPECS: &[(&str, &str)] = &[
    ("GUI:OptionsMenu", "Options"),
    ("GUI:MainMenu", "Main Menu"),
    ("GUI:Keyboard", "Keyboard"),
    ("GUI:Sound", "Sound"),
    ("GUI:DisplayOptions", "Display Options"),
    ("GUI:GameOptions", "Game Options"),
    ("GUI:UIOptions", "UI Options"),
    ("GUI:AudioOptions", "Audio Options"),
    ("GUI:VisualDetails", "Visual Details"),
    ("GUI:Tooltips", "Tooltips"),
    ("GUI:ScrollRate", "Scroll Rate"),
    ("GUI:TargetLines", "Target Lines"),
    ("GUI:ShowHidden", "See Hidden Objects"),
    ("GUI:MusicVolume", "Music Volume"),
    ("GUI:SoundVolume", "Sound Volume"),
    ("GUI:VoiceVolume", "Voice Volume"),
    ("GUI:Blank", ""),
    ("TXT_LOW", "Low"),
    ("TXT_HIGH", "High"),
    ("TXT_SLOWEST", "Slowest"),
    ("TXT_SLOWER", "Slower"),
    ("TXT_SLOW", "Slow"),
    ("TXT_MEDIUM", "Medium"),
    ("TXT_FAST", "Fast"),
    ("TXT_FASTER", "Faster"),
    ("TXT_FASTEST", "Fastest"),
    ("GUI:Back", "Back"),
    ("GUI:GameControls", "Game Controls"),
    ("GUI:Yes", "Yes"),
    ("GUI:No", "No"),
];

const BROWSER: bool = cfg!(all(target_arch = "wasm32", target_os = "unknown"));
/// The Display page's VSync (`GpuContext::set_vsync`). The browser presents
/// with the page's own refresh, so its build has no box.
pub const HAS_VSYNC: bool = !BROWSER;
/// The General page's HD Map Previews (`app::map_picture`). The browser
/// build cannot start the hidden run that draws a map's picture.
pub const HAS_HD_MAP_PREVIEWS: bool = !BROWSER;
/// The General page's Check for Updates: the desktop updater
/// (`app::updater`) checks once the dialog has slid out. The browser build
/// has no updater, and the in-game menu shows it greyed: no slide-out
/// happens there.
pub const HAS_CHECK_FOR_UPDATES: bool = !BROWSER;
/// The column's Mods button, which opens VERA's Mods page
/// (`ui::mods_shell`). The browser build has no Mods folder.
pub const HAS_MODS: bool = !BROWSER;
/// The Esc menu's Set Window Size button. A browser tab's canvas takes its size
/// from the page and an Android window fills the screen, so those builds have
/// none.
pub const HAS_SET_WINDOW_SIZE: bool = !BROWSER && !cfg!(target_os = "android");

/// The `[VERA] Ares=` list's rows, top to bottom; the first is the default.
pub fn ares_choices() -> Vec<crate::util::ares_launch::AresSetting> {
    use crate::util::ares_launch::AresSetting;
    vec![AresSetting::Auto, AresSetting::On, AresSetting::Off]
}

/// The `[VERA] Ares=` list's row text.
pub fn ares_label(setting: crate::util::ares_launch::AresSetting) -> String {
    use crate::util::ares_launch::AresSetting;
    crate::i18n::tr(match setting {
        AresSetting::Auto => "VERA:AresSettingAuto",
        AresSetting::On => "VERA:AresSettingOn",
        AresSetting::Off => "VERA:AresSettingOff",
    })
}

/// The `[VERA] Kratos=` list's rows, top to bottom; the first is the default.
pub fn kratos_choices() -> Vec<crate::util::kratos_launch::KratosSetting> {
    use crate::util::kratos_launch::KratosSetting;
    vec![KratosSetting::Auto, KratosSetting::On, KratosSetting::Off]
}

/// The `[VERA] Kratos=` list's row text.
pub fn kratos_label(setting: crate::util::kratos_launch::KratosSetting) -> String {
    use crate::util::kratos_launch::KratosSetting;
    crate::i18n::tr(match setting {
        KratosSetting::Auto => "VERA:KratosSettingAuto",
        KratosSetting::On => "VERA:KratosSettingOn",
        KratosSetting::Off => "VERA:KratosSettingOff",
    })
}

/// The `[VERA] NPatch=` list's rows, top to bottom; the first is the default.
pub fn npatch_choices() -> Vec<crate::util::npatch_launch::NpatchSetting> {
    use crate::util::npatch_launch::NpatchSetting;
    vec![NpatchSetting::Auto, NpatchSetting::On, NpatchSetting::Off]
}

/// The `[VERA] NPatch=` list's row text.
pub fn npatch_label(setting: crate::util::npatch_launch::NpatchSetting) -> String {
    use crate::util::npatch_launch::NpatchSetting;
    crate::i18n::tr(match setting {
        NpatchSetting::Auto => "VERA:NPatchSettingAuto",
        NpatchSetting::On => "VERA:NPatchSettingOn",
        NpatchSetting::Off => "VERA:NPatchSettingOff",
    })
}

/// The `[VERA] Phobos=` list's rows, top to bottom; the first is the default.
pub fn phobos_choices() -> Vec<crate::util::phobos_launch::PhobosSetting> {
    use crate::util::phobos_launch::PhobosSetting;
    vec![PhobosSetting::Auto, PhobosSetting::On, PhobosSetting::Off]
}

/// The `[VERA] Phobos=` list's row text.
pub fn phobos_label(setting: crate::util::phobos_launch::PhobosSetting) -> String {
    use crate::util::phobos_launch::PhobosSetting;
    crate::i18n::tr(match setting {
        PhobosSetting::Auto => "VERA:PhobosSettingAuto",
        PhobosSetting::On => "VERA:PhobosSettingOn",
        PhobosSetting::Off => "VERA:PhobosSettingOff",
    })
}

/// A Zoom row: the zoom and the battle's size in game pixels in this window,
/// what `App::sync_zoom_pass` will give the match.
pub fn zoom_label(zoom: Zoom, screen: (u32, u32), original_shape: bool) -> String {
    zoom_label_at_density(zoom, screen, original_shape, 100)
}

/// [`zoom_label`] at `density_percent` ([`Zoom::screen_density_percent`]).
pub fn zoom_label_at_density(
    zoom: Zoom,
    (width, height): (u32, u32),
    original_shape: bool,
    density_percent: u32,
) -> String {
    let shape = if original_shape {
        FrameShape::Original
    } else {
        FrameShape::Window
    };
    let geometry = ZoomGeometry::new(
        width,
        height,
        zoom.percent_at_density(width, height, density_percent),
        shape,
    );
    let (width, height) = (&geometry.src_width, &geometry.src_height);
    match zoom {
        Zoom::Auto => {
            crate::i18n::tr_fill("VERA:ZoomAuto", &[("width", width), ("height", height)])
        }
        Zoom::Percent(percent) => crate::i18n::tr_fill(
            "VERA:ZoomPercent",
            &[("percent", &percent), ("width", width), ("height", height)],
        ),
    }
}

/// `[VERA] GraphicsAPI=` selects the renderer at startup. With `auto`, the
/// Windows startup record can switch between Vulkan and DirectX 12 after a
/// failed start (`app::persistence::startup_backend`). `opengl` requests the
/// desktop OpenGL compatibility renderer. wgpu's `WGPU_BACKEND` environment
/// variable takes precedence. The Options window's Display page lists it
/// where it chooses anything ([`HAS_GRAPHICS_API`]); a pick applies at the
/// next start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GraphicsApi {
    #[default]
    Auto,
    Vulkan,
    DirectX12,
    OpenGl,
}

impl GraphicsApi {
    /// The list's rows, top to bottom; the first is the default. DirectX 12
    /// stands before Vulkan as the one a Windows player reaches for.
    const ALL: [Self; 4] = [Self::Auto, Self::DirectX12, Self::Vulkan, Self::OpenGl];

    pub fn from_ini_value(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "vulkan" | "vk" => Self::Vulkan,
            "dx12" | "directx12" | "directx 12" | "d3d12" => Self::DirectX12,
            "opengl" => Self::OpenGl,
            _ => Self::Auto,
        }
    }

    pub fn ini_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::DirectX12 => "dx12",
            Self::OpenGl => "opengl",
        }
    }

    /// The API asked for alone, when the key names one.
    pub fn backend(self) -> Option<wgpu::Backend> {
        match self {
            Self::Auto => None,
            Self::Vulkan => Some(wgpu::Backend::Vulkan),
            Self::DirectX12 => Some(wgpu::Backend::Dx12),
            Self::OpenGl => Some(wgpu::Backend::Gl),
        }
    }

    /// The list's rows, top to bottom.
    pub fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    /// The row's text.
    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Auto => "VERA:GraphicsApiAuto",
            Self::DirectX12 => "VERA:GraphicsApiDirectX12",
            Self::Vulkan => "VERA:GraphicsApiVulkan",
            Self::OpenGl => "VERA:GraphicsApiOpenGl",
        })
    }
}

/// The Graphics API list is on the Display page where the key chooses
/// anything: Windows, with Vulkan and DirectX 12 to choose between and an
/// OpenGL compatibility mode. Metal and the browser have one renderer each.
pub const HAS_GRAPHICS_API: bool = cfg!(target_os = "windows");

/// The Output Device list: the desktop builds pick among the system's playback
/// devices. The browser build plays through the browser's own output.
pub const HAS_AUDIO_OUTPUT: bool = !cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

/// How often an open Options page reads the playback devices again.
const AUDIO_OUTPUTS_REFRESH_MS: u64 = 1_000;

/// One playback device the Output Device list offers, as the audio layer
/// last listed it (`audio::output_health::list_outputs`): when the page
/// opened, then once a second while it is open.
/// VERA's own data: gamemd opens one DirectSound device and offers no choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputChoice {
    /// `[VERA] AudioOutput=`'s value.
    pub id: String,
    /// The name the system shows, in the list's rows.
    pub name: String,
    /// Its short form, on the list's face, which is too narrow for most full
    /// names.
    pub short: String,
}
/// A button of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherButton {
    /// Keyboard, Mods or Main Menu: one of gamemd's parent exits.
    Exit(LauncherParentResult),
    /// Show a settings category from the column or a Game Controls shortcut.
    Category(Category),
    /// Step out of the categories or return to the pause menu.
    InGameBack,
    /// Check for Updates on the General page.
    CheckForUpdates,
    /// Edit Layout on the Interface page.
    EditLayout,
    #[cfg(target_os = "android")]
    ResetPlacementOffset,
    /// The Esc menu's Set Window Size: the window goes back to how a launch opens it.
    SetWindowSize,
    /// Open the in-game Keyboard dialog.
    InGameKeyboard,
    /// Open Themes, including music selection and the volume sliders.
    InGameSound,
    /// Link from the in-game General page to Experimental settings.
    InGameExperimental,
}

/// VERA's battle zoom: the Options combo that took the place of gamemd's
/// resolution list (`0x005601A0..0x00560270`). The window keeps the size the
/// player gives it, and a zoomed match draws its whole frame (battlefield,
/// sidebar, cursor) at the window size divided by the zoom, then scales it up.
/// A whole multiple of 100% scales by whole pixels and stays sharp; the steps
/// between blend neighbouring pixels. The menus fit the window on their own.
/// Saved as `[VERA] Zoom` in VERA.INI, a section gamemd never reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zoom {
    /// The largest sharp zoom that still shows the original 800x600 view.
    /// On Android, one game pixel per density-independent pixel instead
    /// ([`Zoom::percent_at_density`]): a phone's pixels are far smaller than a
    /// monitor's, so the size of the screen decides, not its pixel count.
    #[default]
    Auto,
    /// A fixed zoom in percent: a multiple of [`Zoom::STEP`], at least 100.
    Percent(u32),
}

impl Zoom {
    /// The gap between the fixed choices.
    pub const STEP: u32 = 50;

    /// The combo's rows for a window of `width` x `height`, top to bottom:
    /// Auto, then every step from 100% to the largest this window allows.
    pub fn choices(width: u32, height: u32) -> Vec<Self> {
        std::iter::once(Self::Auto)
            .chain(
                (100..=Self::largest_percent(width, height))
                    .step_by(Self::STEP as usize)
                    .map(Self::Percent),
            )
            .collect()
    }

    /// The largest step that still shows gamemd's smallest mode, 640x480.
    fn largest_percent(width: u32, height: u32) -> u32 {
        let fits = (width.saturating_mul(100) / 640).min(height.saturating_mul(100) / 480);
        (fits / Self::STEP * Self::STEP).max(100)
    }

    /// The window's scale factor (Android: dpi / 160), in percent.
    pub fn screen_density_percent(scale_factor: f64) -> u32 {
        if scale_factor.is_finite() && scale_factor > 0.0 {
            (scale_factor * 100.0).round().min(f64::from(u32::MAX)) as u32
        } else {
            100
        }
    }

    /// Auto on Android: a game pixel per dp, so menus, sidebar and command
    /// bar keep the size a finger needs on any screen, down to gamemd's
    /// smallest mode (640x480). Not a whole factor, so it blends; at phone
    /// densities the blend is far below what an eye resolves.
    fn auto_by_density(width: u32, height: u32, density_percent: u32) -> u32 {
        let fits = (width.saturating_mul(100) / 640).min(height.saturating_mul(100) / 480);
        density_percent.min(fits).max(100)
    }

    /// The zoom in effect for a window of `width` x `height` at
    /// `density_percent` ([`Self::screen_density_percent`]), in percent. A
    /// fixed choice gives way only where it would cut the view below 640x480.
    pub fn percent_at_density(self, width: u32, height: u32, density_percent: u32) -> u32 {
        match self {
            Self::Auto if cfg!(target_os = "android") => {
                Self::auto_by_density(width, height, density_percent)
            }
            Self::Auto => (width / 800).min(height / 600).max(1) * 100,
            Self::Percent(percent) => percent.clamp(100, Self::largest_percent(width, height)),
        }
    }

    /// [`Self::percent_at_density`] at 100% screen density.
    pub fn percent(self, width: u32, height: u32) -> u32 {
        self.percent_at_density(width, height, 100)
    }

    /// The `[VERA] Zoom` value: 0 for Auto, otherwise the percent.
    pub const fn ini_value(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::Percent(percent) => percent as i32,
        }
    }

    /// 1 to 3 are the whole factors the first release saved. Any other value
    /// this build doesn't know reads as Auto.
    pub fn from_ini_value(value: i32) -> Self {
        match u32::try_from(value) {
            Ok(factor @ 1..=3) => Self::Percent(factor * 100),
            Ok(percent @ 100..=10_000) if percent % Self::STEP == 0 => Self::Percent(percent),
            _ => Self::Auto,
        }
    }
}

/// The match frame's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrameShape {
    /// The window's own: a wider window shows more battlefield.
    #[default]
    Window,
    /// gamemd's 4:3 screen, with black bars on a window of any other shape.
    Original,
}

/// Where a zoomed frame sits in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoomGeometry {
    /// Window pixels per 100 source pixels, on each axis; at least 100.
    pub percent: u32,
    pub src_width: u32,
    pub src_height: u32,
    /// The window pixel where source pixel (0, 0) lands.
    pub origin: (u32, u32),
}

impl ZoomGeometry {
    pub fn new(window_width: u32, window_height: u32, percent: u32, shape: FrameShape) -> Self {
        let percent = percent.max(100);
        let mut src_width = (window_width * 100 / percent).max(1);
        let mut src_height = (window_height * 100 / percent).max(1);
        if shape == FrameShape::Original {
            if src_width * 3 > src_height * 4 {
                src_width = (src_height * 4 / 3).max(1);
            } else {
                src_height = (src_width * 3 / 4).max(1);
            }
        }
        let zoom = Self {
            percent,
            src_width,
            src_height,
            origin: (0, 0),
        };
        let (frame_width, frame_height) = zoom.frame_size();
        Self {
            origin: (
                window_width.saturating_sub(frame_width) / 2,
                window_height.saturating_sub(frame_height) / 2,
            ),
            ..zoom
        }
    }

    /// Window pixels per source pixel.
    pub fn scale(self) -> f32 {
        self.percent as f32 / 100.0
    }

    /// Whether every source pixel is a whole block of window pixels.
    pub fn is_sharp(self) -> bool {
        self.percent.is_multiple_of(100)
    }

    /// The scaled frame, in whole window pixels.
    pub fn frame_size(self) -> (u32, u32) {
        (
            self.src_width * self.percent / 100,
            self.src_height * self.percent / 100,
        )
    }

    /// Whether the frame is the whole window, unscaled: no pass is needed.
    pub fn is_whole_window(self, window_width: u32, window_height: u32) -> bool {
        self.percent == 100 && (self.src_width, self.src_height) == (window_width, window_height)
    }

    /// A window point in source pixels. The border clamps to the frame's edge.
    pub fn window_to_source(self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale();
        (
            ((x - self.origin.0 as f32) / scale).clamp(0.0, (self.src_width - 1) as f32),
            ((y - self.origin.1 as f32) / scale).clamp(0.0, (self.src_height - 1) as f32),
        )
    }

    /// A source point in window pixels.
    pub fn source_to_window(self, x: f32, y: f32) -> (f32, f32) {
        let scale = self.scale();
        (
            x * scale + self.origin.0 as f32,
            y * scale + self.origin.1 as f32,
        )
    }
}

/// VERA's sidebar size: how big a battle draws its sidebar, on top of the
/// zoom; the battlefield takes the rest of the frame. Like the zoom, a size
/// never leaves less than gamemd's smallest mode: it needs a battle frame of
/// at least 640x480 at that size. Saved as `[VERA] Sidebar`, the percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum SidebarSize {
    #[default]
    Normal,
    Large,
    ExtraLarge,
}

impl SidebarSize {
    /// The combo's rows, top to bottom, where the frame has room for them.
    const ALL: [Self; 3] = [Self::Normal, Self::Large, Self::ExtraLarge];

    /// The row's text.
    pub fn label(self) -> String {
        crate::i18n::tr(
            [
                "VERA:SidebarNormal",
                "VERA:SidebarLarge",
                "VERA:SidebarExtraLarge",
            ][self as usize],
        )
    }

    /// Frame pixels per 100 sidebar pixels.
    const fn requested_percent(self) -> u32 {
        100 + 50 * self as u32
    }

    fn fits(self, frame_width: u32, frame_height: u32) -> bool {
        let percent = self.requested_percent();
        percent == 100
            || (frame_width * 100 >= 640 * percent && frame_height * 100 >= 480 * percent)
    }

    /// The sizes a battle frame of `frame_width` x `frame_height` has room for.
    pub fn choices(frame_width: u32, frame_height: u32) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|size| size.fits(frame_width, frame_height))
            .collect()
    }

    /// The size in effect: one the frame has no room for gives way to the
    /// largest that fits.
    pub fn in_effect(self, frame_width: u32, frame_height: u32) -> Self {
        Self::ALL
            .into_iter()
            .rev()
            .find(|size| *size <= self && size.fits(frame_width, frame_height))
            .unwrap_or(Self::Normal)
    }

    /// The sidebar's scale in effect, in percent.
    pub fn percent(self, frame_width: u32, frame_height: u32) -> u32 {
        self.in_effect(frame_width, frame_height)
            .requested_percent()
    }

    /// The `[VERA] Sidebar` value: the percent.
    pub const fn ini_value(self) -> i32 {
        self.requested_percent() as i32
    }

    /// Any value this build doesn't know reads as Normal.
    pub const fn from_ini_value(value: i32) -> Self {
        match value {
            150 => Self::Large,
            200 => Self::ExtraLarge,
            _ => Self::Normal,
        }
    }
}

/// The row of `all` a saved `index` names; one this build does not know reads
/// as the first, the original's.
fn saved_row<T: Copy>(all: &[T], index: i32) -> T {
    *usize::try_from(index)
        .ok()
        .and_then(|index| all.get(index))
        .unwrap_or(&all[0])
}

/// VERA's `[VERA] SidebarColumns=`: how many build pictures a sidebar row
/// holds.
///
/// 2 is gamemd's own (GetVisibleSlotCount `0x006AC430` counts `2 * rows`).
/// 3 to 5 share the span the original's two columns take between smaller
/// cells, so the sidebar keeps its width and only its inside changes.
/// Presentation only: it never reaches simulation state or the rules online
/// players compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarColumns {
    #[default]
    Two,
    Three,
    Four,
    Five,
}

impl SidebarColumns {
    /// The list's rows, top to bottom; the first is the default.
    const ALL: [Self; 4] = [Self::Two, Self::Three, Self::Four, Self::Five];

    /// The row's text.
    pub fn label(self) -> String {
        crate::i18n::tr(
            [
                "VERA:SidebarColumnsTwo",
                "VERA:SidebarColumnsThree",
                "VERA:SidebarColumnsFour",
                "VERA:SidebarColumnsFive",
            ][self as usize],
        )
    }

    /// The list's rows, top to bottom.
    pub fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    /// The columns the grid lays.
    pub const fn count(self) -> usize {
        self as usize + 2
    }

    /// The `[VERA] SidebarColumns` value.
    pub const fn ini_value(self) -> i32 {
        self.count() as i32
    }

    /// A value this build does not know reads as the original's two.
    pub fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value - 2)
    }
}

/// VERA's `[VERA] HealthBars=` health-strip policy: which objects draw a
/// health strip.
///
/// gamemd draws a strip for the selected object and a bracket only when it is
/// selected, so [`Self::Vanilla`] is the native rule. The other arms are VERA
/// presentation extensions: they widen the same strip to the objects the local
/// player can see. Nothing here reaches simulation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HealthBarMode {
    /// gamemd: selected objects draw the strip and bracket, the hovered object
    /// draws a bare strip, everything else draws nothing.
    #[default]
    Vanilla,
    /// [`Self::Vanilla`], plus a bare strip on every other object the local
    /// player can see on a revealed cell. Neutral/Special passive houses are
    /// scenery and get no automatic strip.
    Always,
    /// [`Self::Vanilla`], plus a bare strip on every other object the local
    /// player can see on a revealed cell that is below full health. Same
    /// passive-house exclusion as [`Self::Always`].
    AlwaysExceptFull,
}

impl HealthBarMode {
    /// The list's rows, top to bottom; the first is the default.
    const ALL: [Self; 3] = [Self::Vanilla, Self::Always, Self::AlwaysExceptFull];

    /// The row's text.
    pub fn label(self) -> String {
        crate::i18n::tr(
            [
                "VERA:HealthBarsOriginal",
                "VERA:HealthBarsAll",
                "VERA:HealthBarsNotFull",
            ][self as usize],
        )
    }

    /// The list's rows, top to bottom.
    pub fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    /// The `[VERA] HealthBars` value: the row.
    pub const fn ini_value(self) -> i32 {
        self as i32
    }

    /// A value this build does not know reads as the native rule, so a
    /// hand-edited INI never hides the original strip.
    pub fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value)
    }
}

/// The HD art list (`render::hd_switch`, `[VERA] HdArtWithPack=`): Off, the
/// original picture, or On, the HD art over the world and the HD sidebar. The
/// HD art key (Page Up) flips the same setting in a match. Presentation only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HdLook {
    #[default]
    Off,
    On,
}

impl HdLook {
    const ALL: [Self; 2] = [Self::Off, Self::On];

    /// The list's rows, top to bottom.
    pub fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    /// Whether the row turns HD art on.
    pub const fn is_on(self) -> bool {
        matches!(self, Self::On)
    }

    /// The row for the switch's state.
    pub const fn from_on(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }

    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Off => "VERA:HdLookOff",
            Self::On => "VERA:HdLookOn",
        })
    }
}

/// VERA's `[VERA] ColorVisionMode=` whole-viewport colour-vision filter.
///
/// gamemd has no equivalent: this is a presentation-only final-frame pass
/// (`render::color_vision`), never simulation state. `Generic` and
/// `Deuteranopia` are the same correction matrix; the former is just a label
/// for players who cannot name their deficiency. The matrices themselves live
/// in `render/`, so `ui/` owns only the enum and its strings and the app frame
/// maps a mode to a matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorVisionMode {
    /// The retail image; the pass is skipped entirely.
    #[default]
    Off,
    /// "Not sure? Use this": the common red-green correction.
    Generic,
    /// Red-green, green-cone.
    Deuteranopia,
    /// Red-green, red-cone.
    Protanopia,
    /// Blue-yellow; the rarest and least reliable model.
    Tritanopia,
}

impl ColorVisionMode {
    /// The list's rows, top to bottom; the first is the default.
    const ALL: [Self; 5] = [
        Self::Off,
        Self::Generic,
        Self::Deuteranopia,
        Self::Protanopia,
        Self::Tritanopia,
    ];

    /// The row's text.
    pub fn label(self) -> String {
        crate::i18n::tr(
            [
                "VERA:ColorVisionOff",
                "VERA:ColorVisionGeneric",
                "VERA:ColorVisionDeuteranopia",
                "VERA:ColorVisionProtanopia",
                "VERA:ColorVisionTritanopia",
            ][self as usize],
        )
    }

    /// The list's rows, top to bottom.
    pub fn choices() -> Vec<Self> {
        Self::ALL.to_vec()
    }

    /// The `[VERA] ColorVisionMode` value: the row.
    pub const fn ini_value(self) -> i32 {
        self as i32
    }

    /// A value this build does not know reads as `Off`, so a hand-edited INI
    /// never enables a filter the build has no matrix for.
    pub fn from_ini_value(value: i32) -> Self {
        saved_row(&Self::ALL, value)
    }
}

/// One screen the Display list offers, as the window layer reported it when the
/// page opened. VERA's own data: no profile or native code names a monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayChoice {
    /// The window system's own name, `[VERA] Display=`'s value. Windows answers
    /// `\\.\DISPLAY1`; the list shows the part after the last backslash.
    pub id: String,
    pub width: u32,
    pub height: u32,
    /// The mode's refresh rate, when the window system reports one.
    pub refresh_millihertz: Option<u32>,
}

impl DisplayChoice {
    /// The row's text for the `number`th screen of the list (1-based),
    /// `Screen 1: 1920x1080 60Hz`. The window system's own name is not shown:
    /// macOS answers `Monitor #<model number>`, which means nothing to a
    /// player and is the same for two identical monitors. A screen that
    /// reports no refresh rate leaves it out instead of guessing one.
    pub fn label(&self, number: usize) -> String {
        let (width, height) = (&self.width, &self.height);
        match self.refresh_millihertz {
            // A rate the backend does not know, and the zero some virtual
            // adapters report for a mode they do not drive, are both left out
            // rather than shown as a refresh rate of zero.
            Some(millihertz) if millihertz > 0 => crate::i18n::tr_fill(
                "VERA:DisplayScreenRate",
                &[
                    ("number", &number),
                    ("width", width),
                    ("height", height),
                    ("rate", &(millihertz / 1000)),
                ],
            ),
            _ => crate::i18n::tr_fill(
                "VERA:DisplayScreen",
                &[("number", &number), ("width", width), ("height", height)],
            ),
        }
    }
}

/// Which screen the game opens on: the player's pick, or the window system's.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DisplayTarget {
    /// `[VERA] Display=` absent or empty: no screen is named and the window
    /// is never moved, so it opens wherever the window system puts it, as in
    /// every build before this option.
    #[default]
    Auto,
    /// A [`DisplayChoice::id`]. A screen that is gone at the next launch leaves
    /// the id here and opens on the system's choice, like the deleted `Zoom`
    /// steps below.
    Fixed(String),
}

impl DisplayTarget {
    /// The `[VERA] Display=` value: empty for Auto, otherwise the id.
    pub fn ini_value(&self) -> &str {
        match self {
            Self::Auto => "",
            Self::Fixed(id) => id,
        }
    }
    /// An empty or absent key reads as Auto; any other value names a screen,
    /// whether or not it is attached now.
    pub fn from_ini_value(value: &str) -> Self {
        if value.is_empty() {
            Self::Auto
        } else {
            Self::Fixed(value.to_owned())
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ClientFont {
    #[default]
    Classic,
    Noto,
}

impl ClientFont {
    pub fn uses_noto(self) -> bool {
        self == Self::Noto
    }

    pub const CHOICES: [Self; 2] = [Self::Classic, Self::Noto];

    pub fn from_ini_value(value: &str) -> Self {
        if value.eq_ignore_ascii_case("NotoSansCJK") {
            Self::Noto
        } else {
            Self::Classic
        }
    }

    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Noto => "NotoSansCJK",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Classic => "VERA:FontClassic",
            Self::Noto => "VERA:FontNoto",
        }
    }
}

/// `[VERA] LeftSupportPowerLayout=`: how the experimental Left Support Powers
/// & Superweapons sidebar arranges columns. Client presentation only.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LeftSupportPowerLayout {
    /// Separate zones: Tactical Support (left) | Divider | Large Superweapons (right).
    #[default]
    Split,
    /// Continuous multi-column grid flowing top-to-bottom, column-by-column.
    Flow,
}

impl LeftSupportPowerLayout {
    pub const CHOICES: [Self; 2] = [Self::Split, Self::Flow];

    pub fn from_ini_value(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("flow") {
            Self::Flow
        } else {
            Self::Split
        }
    }

    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::Flow => "flow",
        }
    }

    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Split => "VERA:LeftSupportPowerLayoutSplit",
            Self::Flow => "VERA:LeftSupportPowerLayoutFlow",
        })
    }
}

/// `[VERA] LeftSupportPowerScale=`: cameo scale on the experimental Left
/// Support Powers & Superweapons sidebar. Client presentation only.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LeftSupportPowerScale {
    /// 75% compact cameos (default) to fit more support powers per column.
    #[default]
    Compact75,
    /// 100% full-size cameos matching the right sidebar.
    Full100,
}

impl LeftSupportPowerScale {
    pub const CHOICES: [Self; 2] = [Self::Compact75, Self::Full100];

    pub fn from_ini_value(value: i32) -> Self {
        if value == 100 {
            Self::Full100
        } else {
            Self::Compact75
        }
    }

    pub const fn ini_value(self) -> i32 {
        match self {
            Self::Compact75 => 75,
            Self::Full100 => 100,
        }
    }

    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::Compact75 => "VERA:LeftSupportPowerScale75",
            Self::Full100 => "VERA:LeftSupportPowerScale100",
        })
    }
}

/// `[VERA] ChatBoxTopLeft=`: what the original top-left message area shows
/// while the experimental chat box is on. Client presentation only.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ChatBoxTopLeft {
    /// Only system messages; chat goes to the chat box (default).
    #[default]
    SystemOnly,
    /// Every message, as without the chat box.
    Classic,
    /// Nothing; the chat box carries every message.
    Hidden,
}

impl ChatBoxTopLeft {
    pub const CHOICES: [Self; 3] = [Self::SystemOnly, Self::Classic, Self::Hidden];

    pub fn from_ini_value(value: &str) -> Self {
        let value = value.trim();
        if value.eq_ignore_ascii_case("classic") {
            Self::Classic
        } else if value.eq_ignore_ascii_case("hidden") {
            Self::Hidden
        } else {
            Self::SystemOnly
        }
    }

    pub const fn ini_value(self) -> &'static str {
        match self {
            Self::SystemOnly => "system",
            Self::Classic => "classic",
            Self::Hidden => "hidden",
        }
    }

    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Self::SystemOnly => "VERA:ChatBoxTopLeftSystem",
            Self::Classic => "VERA:ChatBoxTopLeftClassic",
            Self::Hidden => "VERA:ChatBoxTopLeftHidden",
        })
    }
}

/// The page's lists. Each list's rows, face and picks come from
/// `OptionsDialogState::shell_list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherComboId {
    /// Switch the active Play Profile on the launcher main page.
    Profile,
    Font,
    Zoom,
    Sidebar,
    SidebarColumns,
    Display,
    HealthBars,
    /// The whole-viewport colour filter.
    ColorVision,
    /// HD art, Off or On (`[VERA] HdArtWithPack=`).
    HdLook,
    /// VERA's interface language. Its rows are each language's own name for
    /// itself, so they need no translation.
    Language,
    /// The Ares extension setting, from the next start
    /// (`util::ares_launch::AresSetting`).
    Ares,
    /// The Kratos extension setting, from the next start
    /// (`util::kratos_launch::KratosSetting`).
    Kratos,
    /// The NPatch extension setting, from the next start
    /// (`util::npatch_launch::NpatchSetting`).
    Npatch,
    /// The Phobos extension setting, from the next start
    /// (`util::phobos_launch::PhobosSetting`).
    Phobos,
    /// The `[VERA] GraphicsAPI=` list: the renderer, from the next start;
    /// on the page where it chooses anything ([`HAS_GRAPHICS_API`]).
    GraphicsApi,
    /// The `[VERA] AudioOutput=` list: the system default, or one playback
    /// device; applied at once ([`HAS_AUDIO_OUTPUT`]).
    AudioOutput,
    /// Experimental: layout mode for the Left Support Powers sidebar (`Split` / `Flow`).
    LeftSupportPowerLayout,
    /// Experimental: cameo icon scale for the Left Support Powers sidebar (`75%` / `100%`).
    LeftSupportPowerScale,
    /// Experimental: what the top-left message area shows while the chat box
    /// is on (`[VERA] ChatBoxTopLeft=`).
    ChatBoxTopLeft,
    /// Player-installed co-pilot client module (`[VERA] Copilot=`, `Copilots/`).
    Copilot,
}

/// The retail captions of [`LAUNCHER_LABEL_SPECS`], read from the string table
/// when the dialog opens and again after a language change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherOptionsLabels(Vec<(&'static str, String)>);

impl LauncherOptionsLabels {
    pub fn resolve(csf: &dyn Fn(&str) -> Option<String>) -> Self {
        Self(
            LAUNCHER_LABEL_SPECS
                .iter()
                .map(|&(key, fallback)| (key, csf(key).unwrap_or_else(|| fallback.to_owned())))
                .collect(),
        )
    }

    /// `key`'s text; empty for a key the table doesn't hold.
    pub fn get(&self, key: &str) -> &str {
        self.0
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, text)| text)
    }

    /// Show `text` for `key`: VERA's Esc menu opens Options over a page, and
    /// its Main Menu button returns there as Back.
    pub fn set(&mut self, key: &str, text: String) {
        if let Some(entry) = self.0.iter_mut().find(|(k, _)| *k == key) {
            entry.1 = text;
        }
    }
}

/// Android classic sidebar placement, in density-independent pixels from the finger.
#[cfg(target_os = "android")]
pub const DEFAULT_PLACEMENT_OFFSET: [i32; 2] = [-24, -32];
#[cfg(target_os = "android")]
pub const PLACEMENT_OFFSET_LIMIT: i32 = 64;

/// Per-notch mouse-wheel zoom step in percent (`[VERA] WheelZoomStep=`,
/// 1..=20%, default 4%).
pub const WHEEL_ZOOM_STEP_MIN: u8 = 1;
pub const WHEEL_ZOOM_STEP_DEFAULT: u8 = 4;
pub const WHEEL_ZOOM_STEP_MAX: u8 = 20;

/// Clamp a `[VERA] WheelZoomStep=` integer into the supported percentage range.
pub fn clamp_wheel_zoom_step(value: i32) -> u8 {
    value.clamp(i32::from(WHEEL_ZOOM_STEP_MIN), i32::from(WHEEL_ZOOM_STEP_MAX)) as u8
}

/// Wheel zoom spring smoothness (`[VERA] WheelZoomSmoothness=`, 0 = instant,
/// 6 = default smooth glide, 10 = smoothest).
pub const WHEEL_ZOOM_SMOOTHNESS_MIN: u8 = 0;
pub const WHEEL_ZOOM_SMOOTHNESS_DEFAULT: u8 = 6;
pub const WHEEL_ZOOM_SMOOTHNESS_MAX: u8 = 10;

/// Clamp a `[VERA] WheelZoomSmoothness=` integer into the supported range.
pub fn clamp_wheel_zoom_smoothness(value: i32) -> u8 {
    value.clamp(
        i32::from(WHEEL_ZOOM_SMOOTHNESS_MIN),
        i32::from(WHEEL_ZOOM_SMOOTHNESS_MAX),
    ) as u8
}

/// EVA Notification Compensation throttle level (`[VERA]
/// EvaNotificationCompensation=`, 0 = Off, 1 = Low, 2 = Medium, 3 = High).
pub const EVA_NOTIFICATION_COMPENSATION_MIN: u8 = 0;
pub const EVA_NOTIFICATION_COMPENSATION_MAX: u8 = 3;
pub const EVA_NOTIFICATION_COMPENSATION_DEFAULT: u8 = 0;

/// Clamp a `[VERA] EvaNotificationCompensation=` integer into the supported range.
pub fn clamp_eva_notification_compensation(value: i32) -> u8 {
    value.clamp(
        i32::from(EVA_NOTIFICATION_COMPENSATION_MIN),
        i32::from(EVA_NOTIFICATION_COMPENSATION_MAX),
    ) as u8
}

/// The sliders, in [`LauncherOptionsValues::positions`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherTrackbarId {
    Detail,
    Scroll,
    Score,
    Sound,
    Voice,
    /// How strongly the `[Colors]` team-colour bands are boosted, on the
    /// [`crate::rules::house_colors`] scale: position 0 is the retail strength.
    HouseColorStrength,
    /// Number of build cameos shown per sidebar row.
    SidebarColumns,
    /// Per-notch wheel zoom percentage (`1..=20`, default `4`).
    WheelZoomStep,
    /// Wheel zoom spring smoothness (`0..=10`, `0` = instant, default `6`).
    WheelZoomSmoothness,
    #[cfg(target_os = "android")]
    PlacementOffsetX,
    #[cfg(target_os = "android")]
    PlacementOffsetY,
    /// EVA Notification Compensation accessibility throttle (`0..=3`, `0` = Off).
    EvaNotificationCompensation,
    /// The in-game menu's Game Speed, the slider of gamemd's Game Controls
    /// (`0xBBB` control `0x529`). The profile pack leaves it out: the menu
    /// sets it up with [`OptionsDialogState::set_in_game_controls`] and
    /// applies it on close.
    GameSpeed,
}

impl LauncherTrackbarId {
    pub const COUNT: usize = Self::GameSpeed as usize + 1;

    #[cfg(target_os = "android")]
    pub const OFFSET_AXES: [Self; 2] = [Self::PlacementOffsetX, Self::PlacementOffsetY];

    /// The available captions for sliders without a value plaque.
    /// Game Speed gets its captions from the in-game menu.
    const fn steps(self) -> &'static [&'static str] {
        match self {
            Self::Detail => &["TXT_LOW", "TXT_HIGH"],
            Self::Scroll => &[
                "TXT_SLOWEST",
                "TXT_SLOWER",
                "TXT_SLOW",
                "TXT_MEDIUM",
                "TXT_FAST",
                "TXT_FASTER",
                "TXT_FASTEST",
            ],
            Self::EvaNotificationCompensation => &[
                "VERA:EvaNotificationCompensationOff",
                "VERA:EvaNotificationCompensationLow",
                "VERA:EvaNotificationCompensationMedium",
                "VERA:EvaNotificationCompensationHigh",
            ],
            _ => &[],
        }
    }

    const fn maximum(self) -> u8 {
        match self {
            Self::Score | Self::Sound | Self::Voice => 10,
            Self::GameSpeed => crate::ui::shell::game_speed::MAX_POSITION as u8,
            Self::SidebarColumns => (SidebarColumns::ALL.len() - 1) as u8,
            Self::WheelZoomStep => WHEEL_ZOOM_STEP_MAX - WHEEL_ZOOM_STEP_MIN,
            Self::WheelZoomSmoothness => WHEEL_ZOOM_SMOOTHNESS_MAX - WHEEL_ZOOM_SMOOTHNESS_MIN,
            #[cfg(target_os = "android")]
            Self::PlacementOffsetX | Self::PlacementOffsetY => (PLACEMENT_OFFSET_LIMIT * 2) as u8,
            Self::HouseColorStrength => {
                crate::rules::house_colors::STRENGTH_MAX - crate::rules::house_colors::STRENGTH_MIN
            }
            _ => self.steps().len() as u8 - 1,
        }
    }

    /// The slider's value at position 0. VERA's strength slider runs on the
    /// levels it stands for, so its plaque reads the level.
    const fn value_base(self) -> i32 {
        match self {
            Self::HouseColorStrength => crate::rules::house_colors::STRENGTH_MIN as i32,
            Self::SidebarColumns => 2,
            Self::WheelZoomStep => WHEEL_ZOOM_STEP_MIN as i32,
            Self::WheelZoomSmoothness => WHEEL_ZOOM_SMOOTHNESS_MIN as i32,
            #[cfg(target_os = "android")]
            Self::PlacementOffsetX | Self::PlacementOffsetY => -PLACEMENT_OFFSET_LIMIT,
            _ => 0,
        }
    }

    /// Detail and Scroll show captions above their tracks instead of a plaque.
    pub const fn plaque_reserve(self) -> i32 {
        match self {
            Self::Score | Self::Sound | Self::Voice | Self::SidebarColumns => 50,
            #[cfg(target_os = "android")]
            Self::PlacementOffsetX | Self::PlacementOffsetY => 50,
            _ => 0,
        }
    }

    const fn is_audio(self) -> bool {
        matches!(self, Self::Score | Self::Sound | Self::Voice)
    }

    /// Team colour strength is baked into the colour tables at match load.
    pub const fn fixed_in_match(self) -> bool {
        matches!(self, Self::HouseColorStrength)
    }
}

/// The boxes, in [`LauncherOptionsValues::checks`] order. Retail's first
/// three apply with the accepted pack; VERA's take effect as they change
/// (`app::persistence::options::launcher`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherCheckboxId {
    Tooltips,
    TargetLines,
    ShowHidden,
    /// The window fills the screen: the window's own state, never the pack.
    FullScreen,
    /// Battles keep gamemd's 4:3 screen shape instead of the window's.
    OriginalShape,
    /// The startup splash, the menu movie, the offline Skirmish background
    /// and the LAN/WOL lobby backgrounds use Yuri's Revenge's art instead of
    /// Red Alert 2's.
    ///
    /// User-set scope: this box switches only those surfaces. Every other
    /// shell screen follows gamemd's ordinary asset lookup (see
    /// `render::skirmish_shell_chrome`), whatever the box says. Widening it
    /// needs the user's explicit request.
    YrOriginalStyle,
    /// The music plays both editions' songs, Red Alert 2's and Yuri's
    /// Revenge's; off, each edition plays only its own. Takes effect at once.
    MixEditionPlaylists,
    /// Blasts in sight carry further and the battle gets quieter as the
    /// camera zooms out; off, the original's sound
    /// (`audio::sfx::distance`). Takes effect at once.
    DistanceSound,
    /// Shift + left click on a mobile build cameo queues several copies.
    ShiftQueue,
    /// The player's damaged buildings are sent the Repair order by themselves.
    AutoRepair,
    /// Android applies the saved edition when the player next starts the app.
    #[cfg(target_os = "android")]
    Ra2Mode,
    /// Horizon (Switch): write verbose info logs and periodic diagnostics to SD.
    #[cfg(target_os = "horizon")]
    DiagnosticLogs,
    /// The wheel changes battle view distance.
    MouseWheelZoom,
    /// Scrolling over a mobile unit cameo queues or cancels builds.
    ScrollWheelQueue,
    /// Android's battles play with touch buttons in place of the sidebar and
    /// the command bar, from the next battle (`[VERA] TouchControls=`).
    #[cfg(target_os = "android")]
    TouchControls,
    #[cfg(target_os = "android")]
    TouchCameraStick,
    #[cfg(target_os = "android")]
    PinchZoom,
    /// Optional touch gestures with the classic sidebar only.
    #[cfg(target_os = "android")]
    ClassicTouch,
    /// Alternative controls: left selects, right commands.
    RightClickOrders,
    /// In Place Beacon mode a left click on the radar places the beacon there.
    MinimapBeacons,
    /// The cursors of players sharing the local House show on the battlefield.
    TeammateCursors,
    /// The pointer stays inside the game window.
    LockCursor,
    /// The window, taskbar and Dock show VERA's artwork instead of the red star.
    VeraIcon,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    DiscordPresence,
    /// A sidebar drawn at a whole multiple draws its radar at that multiple.
    HdRadar,
    /// The online client's enlarged art draws lightly smoothed.
    SmoothOnlineMenus,
    /// The main menu, Single Player, Movies & Credits, Skirmish and Options
    /// fill a wide window.
    WideMainMenu,
    VSync,
    /// Moving tanks draw between two committed simulation poses.
    RenderInterpolation,
    /// Battles draw at the monitor's refresh rate where draw time allows
    /// (`[VERA] HighRefreshRateInBattle=`), with either VSync setting.
    HighRefreshRateInBattle,
    /// The setup screens' map preview shows VERA's drawing of the whole map.
    HdMapPreviews,
    /// The window's FPS readout: live state no profile stores.
    PerformanceStats,
    /// The next launch skips `Init_Game`'s logo movie (`0x0052C5E2`).
    SkipIntro,
    /// Arms Ctrl+Alt+K, which switches every label between its text and its key.
    ShowStringKeys,
    /// VERA's `[EndGameScreens]` stages, each read when a match ends: the
    /// score page's picture, its music, and waiting for a beaten commander's
    /// losing clip. They need a mod's or map's data, so only VERA.INI sets
    /// them ([`Self::ini_only`]).
    CustomEndGameBanner,
    CustomEndGameScore,
    CustomEndGameMovie,
    /// A mod's or map's computer commanders play their clips in the radar in
    /// skirmish (`docs/en/ini-commander-personalities.md`). Set in VERA.INI
    /// ([`Self::ini_only`]).
    CommanderFeedback,
    DetailedEvaText,
    /// Quick status rows (repair/reload countdowns today, more later).
    ConvenienceHelp,
    /// A structure PRODUCE queues behind a running or completed building: a
    /// rule switch the next offline scenario reads (`rules::personal_rules`).
    BuildingProductionQueue,
    /// The super weapon timer list shows six lines and pages the rest.
    CompactSuperTimers,
    /// VERA's box: the super weapon timer list shows one line per team and
    /// super weapon type instead of one per Super. Default off; the next
    /// timer draw reads it.
    GroupedSuperTimers,
    /// Android experimental: in 6-tab mode, non-production Touch HUD drawers
    /// keep the 4-tab width rules (`[VERA] TouchHudCompactDrawers=`), under
    /// `ExperimentalMaster` and `SidebarSixTabs`.
    #[cfg(target_os = "android")]
    TouchHudCompactDrawers,
    /// VERA's switch over the experimental gameplay and UI features below
    /// it (`[VERA] ExperimentalMaster=`). Default off; while off the boxes
    /// under it grey out and keep their ticks
    /// ([`OptionsDialogState::checkbox_enabled`]).
    ExperimentalMaster,
    /// Experimental: the sidebar splits Vehicles into Vehicles, Aircraft and
    /// Naval tabs (`[VERA] SidebarSixTabs=`), under `ExperimentalMaster`.
    SidebarSixTabs,
    /// Experimental: every factory building has its own production queue
    /// (`[VERA] PerFactoryQueues=`), under `ExperimentalMaster`. A rule
    /// switch the next offline scenario reads (`rules::personal_rules`);
    /// network games play without it.
    PerFactoryQueues,
    /// Experimental: moves support powers and superweapons to a C&C 3-style
    /// unlimited multi-column left sidebar (`[VERA] LeftSupportPowerBar=`),
    /// under `ExperimentalMaster`.
    LeftSupportPowerBar,
    /// Experimental: shows `#1..#N` silo index badges on multi-building
    /// superweapon slots in the Left Support Powers bar
    /// (`[VERA] LeftSupportPowerNumbers=`), default off.
    LeftSupportPowerNumbers,
    /// Experimental: draw the local player's build area perimeter while
    /// placing a building (`[VERA] BuildPerimeter=`), default on.
    BuildPerimeter,
    /// Experimental: a tabbed chat box at the bottom left during matches
    /// (`[VERA] ChatBox=`), under `ExperimentalMaster`, default off.
    ChatBox,
    /// Experimental: draw a translucent preview of the selected building while
    /// placing (`[VERA] PlacementPreview=`), default off.
    PlacementPreview,
    /// `[VERA] SkirmishCheats=`: allow offline cheat codes and the in-game
    /// Cheat Panel in offline Skirmish and Campaign. Default off; never
    /// admitted in online matches or replays.
    AllowCheats,
    /// `[VERA] AutomationAllowed=`: allow Wasm client modules (including a
    /// player co-pilot) to send automated orders in offline Skirmish. Online
    /// rooms decide this per room (`HostRules::automation_allowed`).
    AutomationAllowed,
}

impl LauncherCheckboxId {
    pub const COUNT: usize = Self::AutomationAllowed as usize + 1;

    /// Whether the box is an experimental feature under `ExperimentalMaster`.
    pub const fn is_experimental(self) -> bool {
        #[cfg(target_os = "android")]
        if matches!(self, Self::TouchHudCompactDrawers) {
            return true;
        }
        matches!(
            self,
            Self::SidebarSixTabs
                | Self::PerFactoryQueues
                | Self::LeftSupportPowerBar
                | Self::LeftSupportPowerNumbers
                | Self::BuildPerimeter
                | Self::ChatBox
                | Self::PlacementPreview
        )
    }

    /// Whether only VERA.INI (or a Play Profile file) sets it: these do
    /// nothing without a mod's or map's own data, so no menu shows them.
    pub const fn ini_only(self) -> bool {
        matches!(
            self,
            Self::CustomEndGameBanner
                | Self::CustomEndGameScore
                | Self::CustomEndGameMovie
                | Self::CommanderFeedback
        )
    }

    /// Whether a toggle publishes: retail's three apply with the accepted
    /// pack (`0x0055FAA0`); VERA's publish each change.
    const fn publishes(self) -> bool {
        !matches!(self, Self::Tooltips | Self::TargetLines | Self::ShowHidden)
    }
}

/// One control of a page, named by the id its value and events go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    List(LauncherComboId),
    Slider(LauncherTrackbarId),
    Checkbox(LauncherCheckboxId),
}

impl Setting {
    /// The setting's caption and status help (`0x00604729..0x00604838` for
    /// retail's).
    pub fn text(self) -> (&'static str, &'static str) {
        if self == Self::Slider(LauncherTrackbarId::SidebarColumns) {
            return ("VERA:SidebarColumns", "VERA:SidebarColumnsHelp");
        }
        if self == Self::List(LauncherComboId::Profile) {
            return ("VERA:Profiles", "VERA:ProfileMenuHelp");
        }
        ROWS.iter()
            .find(|row| row.setting == self)
            .map_or(("", ""), |row| (row.caption, row.help))
    }

    /// Whether this build exposes it in Options and desktop settings: the browser
    /// build has no VSync, High Refresh Rate or HD Map Previews, and only Windows
    /// has a Graphics API to pick. The [`LauncherCheckboxId::ini_only`] boxes
    /// stay hidden while VERA.INI still reads them.
    pub const fn available(self) -> bool {
        match self {
            Self::Checkbox(
                LauncherCheckboxId::VSync | LauncherCheckboxId::HighRefreshRateInBattle,
            ) => HAS_VSYNC,
            Self::List(LauncherComboId::GraphicsApi) => HAS_GRAPHICS_API,
            Self::List(LauncherComboId::AudioOutput) => HAS_AUDIO_OUTPUT,
            Self::Checkbox(LauncherCheckboxId::HdMapPreviews) => HAS_HD_MAP_PREVIEWS,
            Self::Checkbox(id) => !id.ini_only(),
            _ => true,
        }
    }
}

/// A row of the settings table: a setting, the page it sits on, its caption
/// and its status help, retail's string-table keys or VERA's own labels.
pub struct Row {
    /// Persistent desktop options protocol ID, independent of row order.
    pub id: &'static str,
    pub setting: Setting,
    pub page: Category,
    pub caption: &'static str,
    pub help: &'static str,
}

/// A row; one named by `"Name"` alone takes VERA's `VERA:Name` caption and
/// `VERA:NameHelp` help. `$kind` names both the [`Setting`] and its id enum.
macro_rules! row {
    ($page:ident, $kind:ident($id:ident), $name:literal) => {
        row!(
            $page,
            $kind($id),
            concat!("VERA:", $name),
            concat!("VERA:", $name, "Help")
        )
    };
    ($page:ident, $kind:ident($id:ident), $caption:expr, $help:expr) => {
        Row {
            id: stringify!($id),
            setting: Setting::$kind($kind::$id),
            page: Category::$page,
            caption: $caption,
            help: $help,
        }
    };
}

/// Every setting, page by page, top to bottom. Retail `0xD5` lays its
/// controls out in four bands whose headings name the first four pages; VERA
/// adds Controls and General. Display groups its kinds: the lists (Windows
/// adds Graphics API after Display, with the other lists about where and how
/// the game draws), the two sliders, then the boxes. The sliders stand above
/// VSync, which the browser build lacks, so both builds put them in the same
/// place: at 640x480's 0.8 fit a slider's place decides whether it keeps its
/// frame art.
pub const ROWS: &[Row] = {
    use LauncherCheckboxId as Checkbox;
    use LauncherComboId as List;
    use LauncherTrackbarId as Slider;
    &[
        row!(Display, List(Zoom), "Zoom"),
        row!(Display, List(Display), "Display"),
        row!(Display, List(GraphicsApi), "GraphicsApi"),
        row!(Display, List(ColorVision), "ColorVision"),
        row!(Display, Slider(HouseColorStrength), "HouseColorStrength"),
        row!(
            Display,
            Slider(Detail),
            "GUI:VisualDetails",
            "STT:MainOptSliderVisual"
        ),
        row!(Display, Checkbox(FullScreen), "FullScreen"),
        row!(Display, Checkbox(VSync), "VSync"),
        row!(
            Display,
            Checkbox(HighRefreshRateInBattle),
            "HighRefreshRateInBattle"
        ),
        row!(Display, Checkbox(OriginalShape), "OriginalShape"),
        row!(Display, Checkbox(PerformanceStats), "PerformanceStats"),
        row!(Gameplay, Checkbox(ShiftQueue), "ShiftQueue"),
        row!(
            Gameplay,
            Checkbox(BuildingProductionQueue),
            "BuildingProductionQueue"
        ),
        row!(Gameplay, Checkbox(AutoRepair), "AutoRepair"),
        #[cfg(target_os = "android")]
        row!(Gameplay, Checkbox(Ra2Mode), "Ra2Mode"),
        #[cfg(target_os = "horizon")]
        row!(Display, Checkbox(DiagnosticLogs), "DiagnosticLogs"),
        row!(Gameplay, List(Ares), "AresSetting"),
        row!(Gameplay, List(Kratos), "KratosSetting"),
        row!(Extensions, List(Npatch), "NPatchSetting"),
        row!(Extensions, List(Phobos), "PhobosSetting"),
        row!(Extensions, List(Copilot), "Copilot"),
        row!(
            Extensions,
            Checkbox(AutomationAllowed),
            "VERA:AllowAutomation",
            "VERA:AllowAutomationHelp"
        ),
        row!(
            Gameplay,
            Checkbox(CustomEndGameBanner),
            "CustomEndGameBanner"
        ),
        row!(Gameplay, Checkbox(CustomEndGameScore), "CustomEndGameScore"),
        row!(Gameplay, Checkbox(CustomEndGameMovie), "CustomEndGameMovie"),
        row!(Gameplay, Checkbox(CommanderFeedback), "CommanderFeedback"),
        row!(
            Gameplay,
            Checkbox(AllowCheats),
            "VERA:SkirmishCheats",
            "VERA:SkirmishCheatsHelp"
        ),
        row!(Interface, List(Sidebar), "Sidebar"),
        row!(Interface, List(SidebarColumns), "SidebarColumns"),
        row!(Interface, Checkbox(HdRadar), "HdRadar"),
        row!(Interface, List(HealthBars), "HealthBars"),
        row!(
            Interface,
            Checkbox(Tooltips),
            "GUI:Tooltips",
            "STT:MainOptCBoxTooltips"
        ),
        row!(
            Interface,
            Checkbox(TargetLines),
            "GUI:TargetLines",
            "STT:MainOptCBoxTargetLines"
        ),
        row!(
            Interface,
            Checkbox(ShowHidden),
            "GUI:ShowHidden",
            "STT:MainOptCBoxHidden"
        ),
        row!(
            Interface,
            Checkbox(CompactSuperTimers),
            "CompactSuperTimers"
        ),
        row!(
            Interface,
            Checkbox(GroupedSuperTimers),
            "GroupedSuperTimers"
        ),
        row!(Interface, Checkbox(DetailedEvaText), "DetailedEvaText"),
        row!(Interface, Checkbox(ConvenienceHelp), "ConvenienceHelp"),
        row!(
            Interface,
            Slider(EvaNotificationCompensation),
            "EvaNotificationCompensation"
        ),
        row!(Interface, Checkbox(TeammateCursors), "TeammateCursors"),
        row!(Audio, List(AudioOutput), "AudioOutput"),
        row!(
            Audio,
            Slider(Score),
            "GUI:MusicVolume",
            "STT:MainOptSliderMusic"
        ),
        row!(
            Audio,
            Slider(Sound),
            "GUI:SoundVolume",
            "STT:MainOptSliderSound"
        ),
        row!(
            Audio,
            Slider(Voice),
            "GUI:VoiceVolume",
            "STT:MainOptSliderVoice"
        ),
        row!(Audio, Checkbox(MixEditionPlaylists), "MixEditionPlaylists"),
        row!(Audio, Checkbox(DistanceSound), "DistanceSound"),
        row!(
            Controls,
            Slider(Scroll),
            "GUI:ScrollRate",
            "STT:MainOptSliderScroll"
        ),
        row!(Controls, Checkbox(RightClickOrders), "RightClickOrders"),
        row!(Controls, Checkbox(MinimapBeacons), "MinimapBeacons"),
        row!(Controls, Checkbox(MouseWheelZoom), "MouseWheelZoom"),
        row!(Controls, Slider(WheelZoomStep), "WheelZoomStep"),
        row!(Controls, Slider(WheelZoomSmoothness), "WheelZoomSmoothness"),
        row!(Controls, Checkbox(ScrollWheelQueue), "ScrollWheelQueue"),
        #[cfg(target_os = "android")]
        row!(Controls, Checkbox(TouchControls), "TouchControls"),
        #[cfg(target_os = "android")]
        row!(Controls, Checkbox(TouchCameraStick), "TouchCameraStick"),
        #[cfg(target_os = "android")]
        row!(Controls, Checkbox(PinchZoom), "PinchZoom"),
        #[cfg(target_os = "android")]
        row!(Controls, Checkbox(ClassicTouch), "ClassicTouch"),
        #[cfg(target_os = "android")]
        row!(Controls, Slider(PlacementOffsetX), "PlacementOffsetX"),
        #[cfg(target_os = "android")]
        row!(Controls, Slider(PlacementOffsetY), "PlacementOffsetY"),
        row!(Controls, Checkbox(LockCursor), "LockCursor"),
        row!(General, List(Language), "Language"),
        row!(General, List(Font), "Font"),
        // VERA's HD art switch; Display is full at 640x480.
        row!(General, List(HdLook), "HdLook"),
        row!(General, Checkbox(YrOriginalStyle), "YrOriginalStyle"),
        row!(
            General,
            Checkbox(RenderInterpolation),
            "RenderInterpolation"
        ),
        row!(General, Checkbox(SmoothOnlineMenus), "SmoothOnlineMenus"),
        row!(General, Checkbox(WideMainMenu), "WideMainMenu"),
        row!(General, Checkbox(HdMapPreviews), "HdMapPreviews"),
        row!(General, Checkbox(VeraIcon), "VeraIcon"),
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        row!(General, Checkbox(DiscordPresence), "DiscordPresence"),
        row!(General, Checkbox(SkipIntro), "SkipIntro"),
        row!(General, Checkbox(ShowStringKeys), "ShowStringKeys"),
        // The features that change how the game plays, under their master
        // switch: the in-game Experimental page, which General links to
        // (`LauncherButton::InGameExperimental`). The main menu's Experimental
        // page places them itself (`shell::launcher_pages`).
        row!(
            Experimental,
            Checkbox(ExperimentalMaster),
            "ExperimentalMaster"
        ),
        row!(Experimental, Checkbox(BuildPerimeter), "BuildPerimeter"),
        row!(Experimental, Checkbox(PlacementPreview), "PlacementPreview"),
        row!(Experimental, Checkbox(SidebarSixTabs), "SidebarSixTabs"),
        row!(Experimental, Checkbox(PerFactoryQueues), "PerFactoryQueues"),
        #[cfg(target_os = "android")]
        row!(
            Experimental,
            Checkbox(TouchHudCompactDrawers),
            "TouchHudCompactDrawers"
        ),
        row!(
            Experimental,
            Checkbox(LeftSupportPowerBar),
            "LeftSupportPowerBar"
        ),
        row!(
            Experimental,
            List(LeftSupportPowerLayout),
            "LeftSupportPowerLayout"
        ),
        row!(
            Experimental,
            List(LeftSupportPowerScale),
            "LeftSupportPowerScale"
        ),
        row!(
            Experimental,
            Checkbox(LeftSupportPowerNumbers),
            "LeftSupportPowerNumbers"
        ),
        row!(Experimental, Checkbox(ChatBox), "ChatBox"),
        row!(Experimental, List(ChatBoxTopLeft), "ChatBoxTopLeft"),
        // The caption is the in-game menu's own; the help retail's for the Game
        // Options speed slider.
        row!(
            GameControls,
            Slider(GameSpeed),
            "",
            "STT:GameOptSliderSpeed"
        ),
    ]
};

/// The dialog's pages, top to bottom in the right-hand column under retail's
/// Keyboard. Picking a page swaps the controls in place; one set of values
/// covers them all, and the in-game menu shows the same pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Display,
    Gameplay,
    Interface,
    Audio,
    Controls,
    General,
    LauncherMain,
    Enhancements,
    /// VERA's Experimental page, beside Enhancements under the main menu's Options.
    Experimental,
    Extensions,
    /// Quick settings reached from the pause menu.
    GameControls,
}

impl Category {
    /// Every page of the column, in its order.
    pub const ALL: [Self; 6] = [
        Self::Display,
        Self::Gameplay,
        Self::Interface,
        Self::Audio,
        Self::Controls,
        Self::General,
    ];

    /// The page's controls, top to bottom: the build's own.
    pub fn settings(self) -> Vec<Setting> {
        if self == Self::GameControls {
            return shell::GAME_CONTROLS.map(|(setting, _)| setting).to_vec();
        }
        ROWS.iter()
            .filter(|row| row.page == self)
            .map(|row| row.setting)
            .filter(|setting| setting.available())
            .collect()
    }

    /// The page's name: retail's band heading for the four bands `0xD5` has,
    /// VERA's own for Controls and General, and the in-game menu's own button
    /// for Game Controls.
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Display => "GUI:DisplayOptions",
            Self::Gameplay => "GUI:GameOptions",
            Self::Interface => "GUI:UIOptions",
            Self::Audio => "GUI:AudioOptions",
            Self::Controls => "VERA:Controls",
            Self::General => "VERA:General",
            Self::LauncherMain => "GUI:OptionsMenu",
            Self::Enhancements => "VERA:Enhancements",
            Self::Experimental => "VERA:Experimental",
            Self::Extensions => "VERA:ExtensionsOptions",
            Self::GameControls => "GUI:GameControls",
        }
    }

    /// The status help for the page's column button: what the page is for.
    /// Game Controls has no column button.
    pub const fn help(self) -> Option<&'static str> {
        match self {
            Self::Display => Some("VERA:DisplayPageHelp"),
            Self::Gameplay => Some("VERA:GameplayPageHelp"),
            Self::Interface => Some("VERA:InterfacePageHelp"),
            Self::Audio => Some("VERA:AudioPageHelp"),
            Self::Controls => Some("VERA:ControlsPageHelp"),
            Self::General => Some("VERA:GeneralPageHelp"),
            Self::Enhancements => Some("VERA:EnhancementsHelp"),
            Self::Experimental => Some("VERA:ExperimentalHelp"),
            Self::Extensions => Some("VERA:ExtensionsOptionsHelp"),
            Self::LauncherMain | Self::GameControls => None,
        }
    }

    /// A default status-line reminder on pages holding graphics and GPU-memory
    /// settings. Shown while no control has hover help, so it does not replace
    /// the per-control descriptions.
    pub const fn gpu_risk_hint(self) -> Option<&'static str> {
        match self {
            Self::Display | Self::General | Self::LauncherMain => {
                Some("VERA:GpuMemoryRiskHintHelp")
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
/// gamemd-derived: notification order in launcher primary-proc slice
/// `0x0055FDB0..0x0056047A`; owner `OptionsClass__ShowLauncherDialog @
/// 0x0055FC80` consumes these before any parent-result teardown. A list's pick
/// and a VERA box's change publish at once; see their ids for what each does.
pub enum LauncherOptionsEvent {
    ZoomSelected(Zoom),
    SidebarSelected(SidebarSize),
    SidebarColumnsSelected(SidebarColumns),
    HealthBarModeSelected(HealthBarMode),
    /// Played from the next start.
    AresSelected(crate::util::ares_launch::AresSetting),
    /// Played from the next start.
    KratosSelected(crate::util::kratos_launch::KratosSetting),
    NpatchSelected(crate::util::npatch_launch::NpatchSetting),
    /// Played from the next start.
    PhobosSelected(crate::util::phobos_launch::PhobosSetting),
    /// The `[VERA] GraphicsAPI=` list's pick, read at the next start.
    GraphicsApiSelected(GraphicsApi),
    ColorVisionModeSelected(ColorVisionMode),
    /// The HD art list's pick, applied to the next frame.
    HdLookSelected(HdLook),
    FontSelected(ClientFont),
    LeftSupportPowerLayoutSelected(LeftSupportPowerLayout),
    LeftSupportPowerScaleSelected(LeftSupportPowerScale),
    ChatBoxTopLeftSelected(ChatBoxTopLeft),
    DisplaySelected(DisplayTarget),
    /// The Output Device list's pick: a device id, empty for the system
    /// default. Both outputs move to it at once.
    AudioOutputSelected(String),
    /// A language tag.
    LanguageSelected(String),
    /// The main Options page applies this after committing its pending edits.
    ProfileSelected(String),
    /// A player co-pilot `.wasm` file name in `Copilots/`, or empty for Off.
    CopilotSelected(String),
    /// A VERA box's new state ([`LauncherCheckboxId::publishes`]).
    Toggled(LauncherCheckboxId, bool),
    /// The Esc menu's Set Window Size button, applied to the window at once.
    SetWindowSizeRequested,
    /// VERA's team-colour strength, as the level the profile stores.
    HouseColorStrengthChanged(u8),
    /// Per-notch wheel zoom percentage (`1..=20`).
    WheelZoomStepChanged(u8),
    /// Wheel zoom spring smoothness (`0..=10`).
    WheelZoomSmoothnessChanged(u8),
    /// EVA Notification Compensation throttle level (`0..=3`).
    EvaNotificationCompensationChanged(u8),
    #[cfg(target_os = "android")]
    PlacementOffsetChanged([i32; 2]),
    ScorePreview(f32),
    SoundPreview(f32),
    VoicePreview(f32),
    /// The in-game menu's Keyboard and Sound buttons, which that menu routes
    /// (`app::input::pause_menu`).
    InGameKeyboardRequested,
    InGameSoundRequested,
    /// Edit Layout, which the in-game menu routes the same way: it closes and
    /// the layout edit mode starts.
    EditLayoutRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// gamemd-derived: the distinct exits owned by
/// `OptionsClass__ShowLauncherDialog @ 0x0055FC80`; every accepted result first
/// projects through `OptionsClass__ApplyFromLauncherDialog @ 0x0055FAA0`.
pub enum LauncherParentResult {
    Back,
    Keyboard,
    /// VERA's own: the Mods page, a child of the dialog as Keyboard is. The
    /// profile is written before it opens, since Play leaves the game from there.
    Mods,
    /// VERA's own: the Play Profiles page, a child of the dialog as Mods is.
    Profiles,
    Terminal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LauncherOptionsFrameOutput {
    /// The controls' sounds, which play before the events run.
    pub cues: Vec<PageCue>,
    pub events: Vec<LauncherOptionsEvent>,
    pub result: Option<LauncherParentResult>,
    /// Check for Updates: the dialog slides out, then the updater checks.
    pub check_for_updates: bool,
}

/// The dialog's values: a state per box and a position per slider, indexed by
/// their ids, and the lists' choices. Zoom, Display and Language live on the
/// dialog, which knows their choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LauncherOptionsValues {
    pub checks: [bool; LauncherCheckboxId::COUNT],
    /// VERA's team-colour strength stands at its level less
    /// [`crate::rules::house_colors::STRENGTH_MIN`]: position 0 is gamemd's
    /// own bands.
    pub positions: [u8; LauncherTrackbarId::COUNT],
    pub sidebar: SidebarSize,
    pub sidebar_columns: SidebarColumns,
    pub health_bars: HealthBarMode,
    pub ares: crate::util::ares_launch::AresSetting,
    pub kratos: crate::util::kratos_launch::KratosSetting,
    pub npatch: crate::util::npatch_launch::NpatchSetting,
    pub phobos: crate::util::phobos_launch::PhobosSetting,
    /// The Graphics API list's choice; it applies from the next start.
    pub graphics_api: GraphicsApi,
    pub color_vision: ColorVisionMode,
    /// Whether HD art is on.
    pub hd_look: HdLook,
    pub font: ClientFont,
    pub left_support_power_layout: LeftSupportPowerLayout,
    pub left_support_power_scale: LeftSupportPowerScale,
    pub chat_box_top_left: ChatBoxTopLeft,
    /// Whether the running mod brings an HD art pack: without one the list
    /// offers only Off and its help names what it needs.
    pub hd_look_available: bool,
}

impl Default for LauncherOptionsValues {
    fn default() -> Self {
        use LauncherCheckboxId as C;
        let mut checks = [false; C::COUNT];
        for on in [
            C::Tooltips,
            C::TargetLines,
            C::VSync,
            C::RenderInterpolation,
            C::HdMapPreviews,
            C::CommanderFeedback,
            C::BuildPerimeter,
            C::DistanceSound,
            C::TeammateCursors,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            C::DiscordPresence,
            #[cfg(target_os = "android")]
            C::TouchControls,
            #[cfg(target_os = "android")]
            C::TouchCameraStick,
            #[cfg(target_os = "android")]
            C::PinchZoom,
            #[cfg(target_os = "android")]
            C::TouchHudCompactDrawers,
        ] {
            checks[on as usize] = true;
        }
        use LauncherTrackbarId as S;
        let mut positions = [0; S::COUNT];
        for (id, value) in [
            (S::Detail, 1),
            (S::Scroll, 3),
            (S::Score, 4),
            (S::Sound, 7),
            (S::Voice, 7),
            (S::WheelZoomStep, WHEEL_ZOOM_STEP_DEFAULT - WHEEL_ZOOM_STEP_MIN),
            (
                S::WheelZoomSmoothness,
                WHEEL_ZOOM_SMOOTHNESS_DEFAULT - WHEEL_ZOOM_SMOOTHNESS_MIN,
            ),
        ] {
            positions[id as usize] = value;
        }
        #[cfg(target_os = "android")]
        for (id, value) in S::OFFSET_AXES.into_iter().zip(DEFAULT_PLACEMENT_OFFSET) {
            positions[id as usize] = (value - id.value_base()) as u8;
        }
        Self {
            checks,
            positions,
            sidebar: SidebarSize::default(),
            sidebar_columns: SidebarColumns::default(),
            health_bars: HealthBarMode::default(),
            ares: Default::default(),
            kratos: Default::default(),
            npatch: Default::default(),
            phobos: Default::default(),
            graphics_api: GraphicsApi::default(),
            color_vision: ColorVisionMode::default(),
            hd_look: HdLook::default(),
            font: ClientFont::default(),
            left_support_power_layout: LeftSupportPowerLayout::default(),
            left_support_power_scale: LeftSupportPowerScale::default(),
            chat_box_top_left: ChatBoxTopLeft::default(),
            hd_look_available: false,
        }
    }
}

impl Index<LauncherCheckboxId> for LauncherOptionsValues {
    type Output = bool;
    fn index(&self, id: LauncherCheckboxId) -> &bool {
        &self.checks[id as usize]
    }
}

impl IndexMut<LauncherCheckboxId> for LauncherOptionsValues {
    fn index_mut(&mut self, id: LauncherCheckboxId) -> &mut bool {
        &mut self.checks[id as usize]
    }
}

impl Index<LauncherTrackbarId> for LauncherOptionsValues {
    type Output = u8;
    fn index(&self, id: LauncherTrackbarId) -> &u8 {
        &self.positions[id as usize]
    }
}

impl IndexMut<LauncherTrackbarId> for LauncherOptionsValues {
    fn index_mut(&mut self, id: LauncherTrackbarId) -> &mut u8 {
        &mut self.positions[id as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LauncherOptionsPacked {
    pub detail_level: i32,
    pub unit_action_lines: bool,
    pub show_hidden: bool,
    pub tooltips: bool,
    pub scroll_rate: i32,
    pub score_volume: f32,
    pub sound_volume: f32,
    pub voice_volume: f32,
}

impl LauncherOptionsValues {
    /// Compare the pending sliders and checkboxes to their projection on entry.
    pub fn pack(&self) -> LauncherOptionsPacked {
        use LauncherCheckboxId as C;
        use LauncherTrackbarId as S;
        let v = self;
        LauncherOptionsPacked {
            detail_level: if v[S::Detail] == 0 { 0 } else { 2 },
            unit_action_lines: v[C::TargetLines],
            show_hidden: v[C::ShowHidden],
            tooltips: v[C::Tooltips],
            scroll_rate: 6 - i32::from(v[S::Scroll]),
            score_volume: f32::from(v[S::Score]) * 0.1,
            sound_volume: f32::from(v[S::Sound]) * 0.1,
            voice_volume: f32::from(v[S::Voice]) * 0.1,
        }
    }
}

/// gamemd-derived: the fresh launcher trackbars created by primary-proc slice
/// `0x0055FDB0..0x0056047A` reject an out-of-range set-position request and
/// retain constructor position zero rather than clamping it.
pub fn admitted_initial_position(requested: i64, maximum: u8) -> u8 {
    u8::try_from(requested)
        .ok()
        .filter(|value| *value <= maximum)
        .unwrap_or(0)
}

/// gamemd-derived: launcher volume setup in primary-proc slice
/// `0x0055FDB0..0x0056047A`, fed by setters `0x005FA4A0/0x005FA510/0x005FA590`,
/// forms the x87 request `trunc(volume * 10 + 0.5)` before range admission.
pub fn admitted_volume_position(volume: f32) -> u8 {
    let request = f64::from(volume) * 10.0 + 0.5;
    if !request.is_finite() {
        return 0;
    }
    admitted_initial_position(request.trunc() as i64, 10)
}

#[derive(Debug)]
pub struct OptionsDialogState {
    labels: LauncherOptionsLabels,
    values: LauncherOptionsValues,
    zoom: Zoom,
    /// The screens the Display list offers, as the window layer reported them
    /// when this dialog was built, and the list's pick.
    displays: Vec<DisplayChoice>,
    display: DisplayTarget,
    /// The languages the Language list offers, and the tag of the one in
    /// use. Set by [`Self::set_languages`]; empty until then.
    languages: Vec<crate::i18n::LanguageChoice>,
    language: String,
    /// The `.wasm` files in `Copilots/`, and the selected file name (empty: Off).
    /// Set by [`Self::set_copilots`]; empty until then.
    copilots: Vec<String>,
    copilot: String,
    other_automation: bool,
    /// The playback devices the Output Device list offers, the system
    /// default's name, and the saved pick (empty: the default). Set by
    /// [`Self::set_audio_outputs`]; empty until then.
    audio_outputs: Vec<AudioOutputChoice>,
    audio_output_default: Option<AudioOutputChoice>,
    audio_output: String,
    /// When the app reads the devices again ([`Self::audio_outputs_due`]).
    audio_outputs_next_ms: u64,
    /// The size this launch opened the window at, which the Esc menu's Set
    /// Window Size button names.
    launch_window_size: (u32, u32),
    /// The in-game menu's Game Speed caption and one value name per
    /// position.
    game_speed_caption: String,
    game_speed_names: Vec<String>,
    /// Whether the dialog is the in-game menu's: a running match greys what
    /// it keeps as it began.
    in_match: bool,
    launcher_audio_available: bool,
    pending_cues: Vec<PageCue>,
    pending_events: Vec<LauncherOptionsEvent>,
    pending_result: Option<LauncherParentResult>,
    /// The category whose page shows.
    category: Category,
    /// Resolved menu visibility governing Options, Pause, and Esc menus.
    menu_plan: crate::util::play_profiles::MenuPlan,
    /// Choices supplied by the same source as the Skirmish quick selector.
    profile_choices: Vec<crate::ui::skirmish_shell::SkirmishProfileChoice>,
    /// Whether any mod is installed or active (shows the Mods button in Basic).
    has_installed_mods: bool,
    pending_update_check: bool,
    /// The controls on the GUI tree: hit tests, captures, hover, the open
    /// list and the status help.
    shell: shell::ShellGui,
}

impl Default for OptionsDialogState {
    fn default() -> Self {
        let labels = LauncherOptionsLabels::resolve(&|_| None);
        Self::new(
            labels,
            LauncherOptionsValues::default(),
            Zoom::Auto,
            false,
            Vec::new(),
            DisplayTarget::Auto,
        )
    }
}

impl OptionsDialogState {
    /// gamemd-derived: `OptionsClass__ShowLauncherDialog @ 0x0055FC80`
    /// creates each fresh `0xD5` parent, while primary-proc slice
    /// `0x0055FDB0..0x0056047A` admits initial positions; the sliders name
    /// their positions from the start. `displays` and `display` are VERA's own
    /// Display list, which gamemd's `0xD5` has no control for.
    pub fn new(
        labels: LauncherOptionsLabels,
        mut values: LauncherOptionsValues,
        zoom: Zoom,
        launcher_audio_available: bool,
        displays: Vec<DisplayChoice>,
        display: DisplayTarget,
    ) -> Self {
        use LauncherTrackbarId as Slider;
        for id in [
            Slider::Detail,
            Slider::Scroll,
            Slider::Score,
            Slider::Sound,
            Slider::Voice,
        ] {
            values[id] = admitted_initial_position(i64::from(values[id]), id.maximum());
        }
        // VERA's own sliders clamp past-the-end positions to their top level.
        for id in [
            Slider::HouseColorStrength,
            Slider::WheelZoomStep,
            Slider::WheelZoomSmoothness,
            Slider::EvaNotificationCompensation,
        ] {
            values[id] = values[id].min(id.maximum());
        }
        Self {
            labels,
            values,
            zoom,
            displays,
            display,
            languages: Vec::new(),
            language: String::new(),
            copilots: Vec::new(),
            copilot: String::new(),
            other_automation: false,
            audio_outputs: Vec::new(),
            audio_output_default: None,
            audio_output: String::new(),
            audio_outputs_next_ms: 0,
            launch_window_size: (0, 0),
            game_speed_caption: String::new(),
            game_speed_names: Vec::new(),
            in_match: false,
            launcher_audio_available,
            pending_cues: Vec::new(),
            pending_events: Vec::new(),
            pending_result: None,
            category: Category::ALL[0],
            menu_plan: crate::util::play_profiles::MenuPlan::standard(),
            profile_choices: Vec::new(),
            has_installed_mods: true,
            pending_update_check: false,
            shell: shell::ShellGui::default(),
        }
    }

    /// What the Language list offers, and the tag of the language in use.
    pub fn set_languages(&mut self, languages: Vec<crate::i18n::LanguageChoice>, language: String) {
        self.languages = languages;
        self.language = language;
    }

    /// Resolved menu visibility governing Options, Pause, and Esc menus.
    pub fn menu_plan(&self) -> crate::util::play_profiles::MenuPlan {
        self.menu_plan
    }

    /// Update the resolved menu visibility governing Options, Pause, and Esc menus.
    pub fn set_menu_plan(&mut self, plan: crate::util::play_profiles::MenuPlan) {
        self.menu_plan = plan;
    }

    pub fn set_profile_choices(
        &mut self,
        choices: Vec<crate::ui::skirmish_shell::SkirmishProfileChoice>,
    ) {
        self.profile_choices = choices;
    }

    /// Whether any mod is installed or active (used to show `Mods` in Basic).
    pub fn has_installed_mods(&self) -> bool {
        self.has_installed_mods
    }

    /// Update whether any mod is installed or active.
    pub fn set_has_installed_mods(&mut self, has_mods: bool) {
        self.has_installed_mods = has_mods;
    }

    /// What the Co-pilot list offers (`Copilots/*.wasm`), and the saved pick (empty: Off).
    pub fn set_copilots(&mut self, copilots: Vec<String>, selected: String) {
        // Keep the saved value until a pick. Explicitly choosing Off must clear
        // a missing file too, even though the picker already displays Off.
        self.copilot = selected;
        self.copilots = copilots;
    }

    pub fn has_copilot(&self) -> bool {
        !self.copilots.is_empty()
    }

    /// Mods, maps and separately configured controllers share this permission.
    pub fn set_other_automation(&mut self, available: bool) {
        self.other_automation = available;
    }

    pub fn shows_automation(&self) -> bool {
        // The player can always revoke permission after removing a module.
        self.has_copilot() || self.other_automation
            || self.shell_checkbox_checked(LauncherCheckboxId::AutomationAllowed)
    }

    /// Off followed by the installed files. A stale preference is not a choice.
    pub fn copilot_choices(&self) -> Vec<String> {
        std::iter::once(String::new())
            .chain(self.copilots.iter().cloned())
            .collect()
    }

    pub fn copilot_label(&self, file: &str) -> String {
        if file.is_empty() {
            crate::i18n::tr("VERA:CopilotOff")
        } else {
            let choices = self.copilot_choices();
            crate::bot_files::copilot_display_label(file, &choices)
        }
    }

    pub fn copilot(&self) -> &str {
        self.copilots
            .iter()
            .find(|file| file.eq_ignore_ascii_case(&self.copilot))
            .map_or("", String::as_str)
    }

    /// What the Output Device list offers: the playback devices, the name of
    /// the one the system uses by default, and the saved pick.
    pub fn set_audio_outputs(
        &mut self,
        outputs: Vec<AudioOutputChoice>,
        default: Option<AudioOutputChoice>,
        saved: String,
    ) {
        self.audio_outputs = outputs;
        self.audio_output_default = default;
        self.audio_output = saved;
    }

    /// Whether the app should read the playback devices again, once a second
    /// while the page is open, so a default changed in the system's sound
    /// settings, or a device plugged in or out, shows without reopening it.
    pub fn audio_outputs_due(&mut self, now_ms: u64) -> bool {
        if now_ms < self.audio_outputs_next_ms {
            return false;
        }
        self.audio_outputs_next_ms = now_ms.saturating_add(AUDIO_OUTPUTS_REFRESH_MS);
        true
    }

    /// The Output Device list's rows, top to bottom: the system default
    /// (empty), every device listed, then a saved device that is not
    /// plugged in now, so the pick still shows.
    pub fn audio_output_choices(&self) -> Vec<String> {
        let listed = self.audio_outputs.iter().map(|output| output.id.clone());
        let missing = (!self.audio_output.is_empty()
            && !self
                .audio_outputs
                .iter()
                .any(|output| output.id == self.audio_output))
        .then(|| self.audio_output.clone());
        std::iter::once(String::new())
            .chain(listed)
            .chain(missing)
            .collect()
    }

    /// A row's text: `Headphones (2- G333) (Default)` for the system default
    /// (or `System Default` when the system names none), a device by its
    /// name, and a saved device not plugged in now as such. `short` gives the
    /// face's shorter names.
    pub fn audio_output_label(&self, id: &str, short: bool) -> String {
        let name =
            |output: &AudioOutputChoice| if short { &output.short } else { &output.name }.clone();
        if id.is_empty() {
            return match &self.audio_output_default {
                Some(output) => {
                    crate::i18n::tr_fill("VERA:AudioOutputDefault", &[("name", &name(output))])
                }
                None => crate::i18n::tr("VERA:AudioOutputSystemDefault"),
            };
        }
        self.audio_outputs
            .iter()
            .find(|output| output.id == id)
            .map_or_else(|| crate::i18n::tr("VERA:AudioOutputMissing"), name)
    }

    pub fn audio_output(&self) -> &str {
        &self.audio_output
    }

    /// The size this launch opened the window at, width then height.
    pub fn set_launch_window_size(&mut self, size: (u32, u32)) {
        self.launch_window_size = size;
    }

    /// After a language change: the retail captions read from the string
    /// table again, and the slider steps they name with them.
    pub fn set_labels(&mut self, labels: LauncherOptionsLabels) {
        self.labels = labels;
    }

    /// A caption: VERA's (`VERA:`) from its language files, retail's from
    /// the labels the dialog holds.
    fn text(&self, key: &str) -> std::borrow::Cow<'_, str> {
        if key.starts_with("VERA:") {
            crate::i18n::tr(key).into()
        } else {
            self.labels.get(key).into()
        }
    }

    /// Whether a trackbar window is enabled: `0x00560361..0x00560467` (as
    /// `0x6B6300` does for its own three) enables the audio ones only with an
    /// output device (`Audio__HasOutputDevice @ 0x00407000`). VERA's in-game
    /// menu also greys the ones a match keeps as it began.
    pub const fn trackbar_enabled(&self, id: LauncherTrackbarId) -> bool {
        #[cfg(target_os = "android")]
        if matches!(
            id,
            LauncherTrackbarId::PlacementOffsetX | LauncherTrackbarId::PlacementOffsetY
        ) {
            return self.values.checks[LauncherCheckboxId::ClassicTouch as usize]
                && !self.values.checks[LauncherCheckboxId::TouchControls as usize];
        }
        (!id.is_audio() || self.launcher_audio_available) && !(self.in_match && id.fixed_in_match())
    }

    /// Whether a button window is enabled: BBB's init disables its Sound
    /// button without an output device (`0x004E2201..0x004E2223`), and the
    /// in-game page's Sound button stands for it. VERA's Check for Updates
    /// leaves the main menu for the update check, which a match has no place
    /// for, and Edit Layout arranges a match screen, which only a match has.
    pub const fn button_enabled(&self, id: LauncherButton) -> bool {
        match id {
            LauncherButton::InGameSound => self.launcher_audio_available,
            LauncherButton::CheckForUpdates => !self.in_match,
            LauncherButton::EditLayout => self.in_match,
            #[cfg(target_os = "android")]
            LauncherButton::ResetPlacementOffset => {
                self.trackbar_enabled(LauncherTrackbarId::PlacementOffsetX)
            }
            _ => true,
        }
    }

    /// gamemd-derived: the parent snapshot consumed by
    /// `OptionsClass__ApplyFromLauncherDialog @ 0x0055FAA0` maps the six
    /// positions and three normalized checkboxes exactly as below.
    pub fn pack(&self) -> LauncherOptionsPacked {
        self.values.pack()
    }

    /// Make this the in-game menu's dialog: give its Game Speed slider its
    /// caption, the name of each position's speed and where it stands.
    /// The slider runs over the positions
    /// named; a position past its end shows as its first.
    pub fn set_in_game_controls(
        &mut self,
        speed_caption: String,
        speed_names: Vec<String>,
        speed_position: u8,
    ) {
        let speed = LauncherTrackbarId::GameSpeed;
        self.game_speed_caption = speed_caption;
        self.game_speed_names = speed_names;
        self.values[speed] =
            admitted_initial_position(speed_position.into(), self.trackbar_maximum(speed));
        self.in_match = true;
    }

    /// After a language or String Keys change: refresh the in-game Game Speed
    /// captions without moving the Game Speed slider.
    pub fn set_in_game_labels(&mut self, speed_caption: String, speed_names: Vec<String>) {
        self.game_speed_caption = speed_caption;
        self.game_speed_names = speed_names;
    }

    /// The slider's last position. VERA: the in-game Game Speed slider ends
    /// at its last named speed, which under the relay's clock is the lobby's
    /// (`app::input::in_game_options`).
    fn trackbar_maximum(&self, id: LauncherTrackbarId) -> u8 {
        match id {
            LauncherTrackbarId::GameSpeed if !self.game_speed_names.is_empty() => {
                u8::try_from(self.game_speed_names.len() - 1)
                    .map_or(id.maximum(), |last| last.min(id.maximum()))
            }
            _ => id.maximum(),
        }
    }

    pub fn trackbar_position(&self, id: LauncherTrackbarId) -> u8 {
        if id == LauncherTrackbarId::SidebarColumns {
            return (self.values.sidebar_columns.count() - 2) as u8;
        }
        self.values[id]
    }

    /// gamemd-derived: primary-proc slice `0x0055FDB0..0x0056047A` changes
    /// captions and queues preview/cue work only after the integer position
    /// actually changes; the accepted projection remains owned by `0x0055FAA0`.
    fn set_trackbar_position(&mut self, id: LauncherTrackbarId, position: u8) {
        if position > self.trackbar_maximum(id)
            || !self.trackbar_enabled(id)
            || self.trackbar_position(id) == position
        {
            return;
        }
        if id != LauncherTrackbarId::SidebarColumns {
            self.values[id] = position;
        }
        let volume = f32::from(position) * 0.1;
        // The audio sliders preview instead of the notch click.
        let event = match id {
            LauncherTrackbarId::Score => LauncherOptionsEvent::ScorePreview(volume),
            LauncherTrackbarId::Sound => LauncherOptionsEvent::SoundPreview(volume),
            LauncherTrackbarId::Voice => LauncherOptionsEvent::VoicePreview(volume),
            #[cfg(target_os = "android")]
            LauncherTrackbarId::PlacementOffsetX | LauncherTrackbarId::PlacementOffsetY => {
                LauncherOptionsEvent::PlacementOffsetChanged(
                    LauncherTrackbarId::OFFSET_AXES
                        .map(|axis| i32::from(self.values[axis]) + axis.value_base()),
                )
            }
            LauncherTrackbarId::SidebarColumns => {
                self.pending_cues.push(PageCue::ListClick);
                let columns = SidebarColumns::ALL[usize::from(position)];
                self.values.sidebar_columns = columns;
                LauncherOptionsEvent::SidebarColumnsSelected(columns)
            }
            // 61E609..61E6DD: a changed position plays the cue. Game Speed
            // applies when the menu closes. VERA's own sliders publish their
            // stored value immediately.
            id => {
                self.pending_cues.push(PageCue::ListClick);
                match id {
                    LauncherTrackbarId::HouseColorStrength => {
                        LauncherOptionsEvent::HouseColorStrengthChanged(
                            position + crate::rules::house_colors::STRENGTH_MIN,
                        )
                    }
                    LauncherTrackbarId::WheelZoomStep => {
                        LauncherOptionsEvent::WheelZoomStepChanged(position + WHEEL_ZOOM_STEP_MIN)
                    }
                    LauncherTrackbarId::WheelZoomSmoothness => {
                        LauncherOptionsEvent::WheelZoomSmoothnessChanged(
                            position + WHEEL_ZOOM_SMOOTHNESS_MIN,
                        )
                    }
                    LauncherTrackbarId::EvaNotificationCompensation => {
                        LauncherOptionsEvent::EvaNotificationCompensationChanged(position)
                    }
                    _ => return,
                }
            }
        };
        self.pending_events.push(event);
    }

    pub fn shell_checkbox_checked(&self, id: LauncherCheckboxId) -> bool {
        self.values[id]
    }

    /// Whether a box takes clicks: an experimental feature's greys out while
    /// the master switch is off (or its prerequisite box is off) and keeps its tick.
    pub(crate) fn checkbox_enabled(&self, id: LauncherCheckboxId) -> bool {
        #[cfg(target_os = "android")]
        if id == LauncherCheckboxId::TouchHudCompactDrawers {
            return self.values[LauncherCheckboxId::ExperimentalMaster]
                && self.values[LauncherCheckboxId::SidebarSixTabs];
        }
        match id {
            #[cfg(target_os = "android")]
            LauncherCheckboxId::ClassicTouch => !self.values[LauncherCheckboxId::TouchControls],
            #[cfg(target_os = "android")]
            LauncherCheckboxId::TouchCameraStick => self.values[LauncherCheckboxId::TouchControls],
            LauncherCheckboxId::LeftSupportPowerNumbers => {
                self.values[LauncherCheckboxId::ExperimentalMaster]
                    && self.values[LauncherCheckboxId::LeftSupportPowerBar]
            }
            _ => !id.is_experimental() || self.values[LauncherCheckboxId::ExperimentalMaster],
        }
    }

    /// Whether a list takes clicks: the Left Support Powers sidebar's sub-lists
    /// grey out while either the master switch or the left bar box is off, and
    /// keep their saved selections.
    pub(crate) fn combo_enabled(&self, id: LauncherComboId) -> bool {
        match id {
            LauncherComboId::LeftSupportPowerLayout | LauncherComboId::LeftSupportPowerScale => {
                self.values[LauncherCheckboxId::ExperimentalMaster]
                    && self.values[LauncherCheckboxId::LeftSupportPowerBar]
            }
            LauncherComboId::ChatBoxTopLeft => {
                self.values[LauncherCheckboxId::ExperimentalMaster]
                    && self.values[LauncherCheckboxId::ChatBox]
            }
            _ => true,
        }
    }

    fn set_checkbox(&mut self, id: LauncherCheckboxId, checked: bool) {
        if !self.checkbox_enabled(id) {
            return;
        }
        self.values[id] = checked;
        if id.publishes() {
            self.pending_events
                .push(LauncherOptionsEvent::Toggled(id, checked));
        }
    }

    /// Follow a full-screen change the page didn't make (the window's own
    /// title-bar button), so the box shows what the window is.
    pub fn sync_full_screen(&mut self, full_screen: bool) {
        self.values[LauncherCheckboxId::FullScreen] = full_screen;
    }

    /// Follow Ctrl+Alt+F while the page is open, so the box shows the readout.
    pub fn sync_performance_stats(&mut self, shown: bool) {
        self.values[LauncherCheckboxId::PerformanceStats] = shown;
    }

    /// A list's pick, published at once: like gamemd's resolution row
    /// (primary-proc slice `0x0055FDB0..0x0056047A`), the accepted projection
    /// `0x0055FAA0` never owns it. The window moves to a picked screen and a
    /// picked language reads from the next frame, so picking the screen or
    /// language already in use changes nothing.
    fn publish(&mut self, event: LauncherOptionsEvent) {
        use LauncherOptionsEvent as E;
        let v = &mut self.values;
        match &event {
            E::ZoomSelected(zoom) => self.zoom = *zoom,
            E::SidebarSelected(size) => v.sidebar = *size,
            E::SidebarColumnsSelected(columns) => v.sidebar_columns = *columns,
            E::HealthBarModeSelected(mode) => v.health_bars = *mode,
            E::AresSelected(setting) => v.ares = *setting,
            E::KratosSelected(setting) => v.kratos = *setting,
            E::NpatchSelected(setting) => v.npatch = *setting,
            E::PhobosSelected(setting) => v.phobos = *setting,
            E::GraphicsApiSelected(api) => v.graphics_api = *api,
            E::ColorVisionModeSelected(mode) => v.color_vision = *mode,
            E::HdLookSelected(look) => v.hd_look = *look,
            E::FontSelected(font) => v.font = *font,
            E::LeftSupportPowerLayoutSelected(layout) => v.left_support_power_layout = *layout,
            E::LeftSupportPowerScaleSelected(scale) => v.left_support_power_scale = *scale,
            E::ChatBoxTopLeftSelected(choice) => v.chat_box_top_left = *choice,
            E::DisplaySelected(display) if *display == self.display => return,
            E::DisplaySelected(display) => self.display = display.clone(),
            E::AudioOutputSelected(id) if *id == self.audio_output => return,
            E::AudioOutputSelected(id) => self.audio_output = id.clone(),
            E::LanguageSelected(tag) if *tag == self.language => return,
            E::LanguageSelected(tag) => self.language = tag.clone(),
            E::ProfileSelected(id)
                if self
                    .profile_choices
                    .iter()
                    .any(|choice| choice.active && choice.id == *id) =>
            {
                return;
            }
            E::CopilotSelected(file) if *file == self.copilot => return,
            E::CopilotSelected(file) => self.copilot = file.clone(),
            _ => {}
        }
        self.pending_events.push(event);
    }

    /// The Display list's rows, top to bottom: Auto, then every screen the
    /// window layer reported. Auto is first so a profile whose saved screen is
    /// gone still shows a picked row.
    pub fn display_choices(&self) -> Vec<DisplayTarget> {
        std::iter::once(DisplayTarget::Auto)
            .chain(
                self.displays
                    .iter()
                    .map(|choice| DisplayTarget::Fixed(choice.id.clone())),
            )
            .collect()
    }

    /// gamemd-derived: `OptionsClass__ShowLauncherDialog @ 0x0055FC80` gives
    /// Back, Keyboard, and terminal completion distinct parent results; the
    /// first admitted result owns the frame's teardown path.
    pub fn request_result(&mut self, result: LauncherParentResult) {
        if !self.requested() {
            self.pending_result = Some(result);
        }
    }

    pub const fn category(&self) -> Category {
        self.category
    }

    /// Show `category`'s page in place: no slide, and nothing is applied or
    /// saved. A held slider, an open list and a pressed button don't carry
    /// over to the new page. A dialog rebuilt after Keyboard closes reopens
    /// on the page the player left the same way.
    pub fn select_category(&mut self, category: Category) {
        if self.category == category {
            return;
        }
        self.category = category;
        self.shell.clear();
    }

    /// Ask for Check for Updates; like a parent result, the first request of
    /// a frame wins.
    pub fn request_update_check(&mut self) {
        if !self.requested() {
            self.pending_update_check = true;
        }
    }

    fn requested(&self) -> bool {
        self.pending_result.is_some() || self.pending_update_check
    }

    /// gamemd-derived: primary-proc slice `0x0055FDB0..0x0056047A` observes
    /// control notifications in order before owner `0x0055FC80` dispatches a
    /// parent result through accepted projection `0x0055FAA0`.
    pub fn drain_output(&mut self) -> LauncherOptionsFrameOutput {
        LauncherOptionsFrameOutput {
            cues: std::mem::take(&mut self.pending_cues),
            events: std::mem::take(&mut self.pending_events),
            result: self.pending_result.take(),
            check_for_updates: std::mem::take(&mut self.pending_update_check),
        }
    }

    /// VERA's team-colour strength as the level the profile stores: the
    /// slider's position lifted onto the [`crate::rules::house_colors`] scale.
    pub fn house_color_strength(&self) -> u8 {
        self.values[LauncherTrackbarId::HouseColorStrength]
            + crate::rules::house_colors::STRENGTH_MIN
    }

    /// Per-notch wheel zoom percentage (`1..=20`).
    pub fn wheel_zoom_step(&self) -> u8 {
        self.values[LauncherTrackbarId::WheelZoomStep] + WHEEL_ZOOM_STEP_MIN
    }

    /// Wheel zoom spring smoothness (`0..=10`).
    pub fn wheel_zoom_smoothness(&self) -> u8 {
        self.values[LauncherTrackbarId::WheelZoomSmoothness] + WHEEL_ZOOM_SMOOTHNESS_MIN
    }
}

#[cfg(test)]
impl OptionsDialogState {
    /// The screens the Display list offers, in the window layer's order.
    pub fn displays(&self) -> &[DisplayChoice] {
        &self.displays
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    use crate::ui::shell::geom::RectPx;

    /// The frame's cues and events.
    fn drained(state: &mut OptionsDialogState) -> (Vec<PageCue>, Vec<LauncherOptionsEvent>) {
        let output = state.drain_output();
        (output.cues, output.events)
    }

    fn labels() -> LauncherOptionsLabels {
        LauncherOptionsLabels::resolve(&|_| None)
    }

    fn state(audio: bool) -> OptionsDialogState {
        OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Percent(200),
            audio,
            Vec::new(),
            DisplayTarget::Auto,
        )
    }

    /// A category's page in the retail 800x600 window.
    fn page(category: Category) -> LauncherOptionsLayout {
        LauncherOptionsLayout::new(800, 600, category)
    }

    fn checkbox(layout: &LauncherOptionsLayout, id: LauncherCheckboxId) -> RectPx {
        layout.checkbox_rect(id).unwrap()
    }

    /// A click on the icon of the Display page's box `id`.
    fn click_display_box(state: &mut OptionsDialogState, id: LauncherCheckboxId) {
        let layout = page(Category::Display);
        let rect = checkbox(&layout, id);
        state.shell_mouse_down(rect.x + 5, rect.y + 5, &layout);
        state.shell_mouse_up(rect.x + 5, rect.y + 5, &layout);
    }

    #[test]
    fn gpu_risk_hint_is_shown_on_graphics_pages_only() {
        for category in [Category::LauncherMain, Category::Display, Category::General] {
            assert_eq!(
                category.gpu_risk_hint(),
                Some("VERA:GpuMemoryRiskHintHelp"),
                "{category:?}"
            );
        }
        for category in [
            Category::Gameplay,
            Category::Interface,
            Category::Audio,
            Category::Controls,
            Category::Enhancements,
            Category::Experimental,
            Category::Extensions,
            Category::GameControls,
        ] {
            assert_eq!(category.gpu_risk_hint(), None, "{category:?}");
        }
    }

    #[test]
    fn initial_control_requests_reject_out_of_range_and_nonfinite_volume() {
        assert_eq!(admitted_initial_position(-1, 6), 0);
        assert_eq!(admitted_initial_position(7, 6), 0);
        assert_eq!(admitted_initial_position(6, 6), 6);
        assert_eq!(admitted_volume_position(0.74), 7);
        assert_eq!(admitted_volume_position(0.75), 8);
        assert_eq!(admitted_volume_position(-0.2), 0);
        assert_eq!(admitted_volume_position(1.1), 0);
        assert_eq!(admitted_volume_position(f32::NAN), 0);
        assert_eq!(admitted_volume_position(f32::INFINITY), 0);
    }

    #[test]
    fn thumb_down_captures_without_jump_and_captured_motion_is_x_only() {
        let mut state = state(true);
        let layout = page(Category::Controls);
        let id = LauncherTrackbarId::Scroll;
        let rect = layout.trackbar_rect(id).unwrap();
        let before = state.trackbar_position(id);
        let left = state.shell_trackbar_thumb_left(id, rect, layout.scale);
        let y = rect.y + rect.h - 1;
        state.shell_mouse_down(rect.x + left + 5, y, &layout);
        assert_eq!(state.trackbar_position(id), before);
        assert_eq!(state.shell_trackbar_hold(), Some((id, true)));
        state.shell_mouse_move(rect.x + rect.w - 1, y - 400, &layout);
        assert_eq!(state.trackbar_position(id), id.maximum());
        state.shell_mouse_up(rect.x + rect.w - 1, y - 400, &layout);
        assert_eq!(state.shell_trackbar_hold(), None);
    }

    #[test]
    fn checkbox_hit_is_strict_icon_square_and_cue_follows_toggle() {
        let mut state = state(true);
        let layout = page(Category::Interface);
        let rect = checkbox(&layout, LauncherCheckboxId::Tooltips);
        let click = |state: &mut OptionsDialogState, x, y| {
            state.shell_mouse_down(rect.x + x, rect.y + y, &layout);
            state.shell_mouse_up(rect.x + x, rect.y + y, &layout);
        };
        assert!(state.values[LauncherCheckboxId::Tooltips]);
        click(&mut state, 17, rect.h - 1);
        assert!(!state.values[LauncherCheckboxId::Tooltips]);
        assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![]));
        click(&mut state, 18, 5);
        click(&mut state, 80, 5);
        assert!(!state.values[LauncherCheckboxId::Tooltips]);
        assert_eq!(drained(&mut state), (vec![], vec![]));
    }

    #[test]
    fn original_shape_box_reports_each_toggle_after_its_cue() {
        let mut state = state(true);
        for checked in [true, false] {
            click_display_box(&mut state, LauncherCheckboxId::OriginalShape);
            assert_eq!(state.values[LauncherCheckboxId::OriginalShape], checked);
            let event = LauncherOptionsEvent::Toggled(LauncherCheckboxId::OriginalShape, checked);
            assert_eq!(drained(&mut state), (vec![PageCue::Checkbox], vec![event]));
        }
        // Applied at once, so the accepted pack never carries it.
        click_display_box(&mut state, LauncherCheckboxId::OriginalShape);
        assert_eq!(state.pack(), self::state(true).pack());
    }

    #[test]
    fn android_auto_zoom_gives_a_dp_per_game_pixel_down_to_640x480() {
        // A 420 dpi phone's 2400x1080 gets 225% (1066x480), not 100%; a 320
        // dpi 2560x1600 tablet keeps 200%; an mdpi screen stays unzoomed.
        assert_eq!(Zoom::auto_by_density(2400, 1080, 263), 225);
        assert_eq!(Zoom::auto_by_density(1080, 2400, 263), 168);
        assert_eq!(Zoom::auto_by_density(2560, 1600, 200), 200);
        assert_eq!(Zoom::auto_by_density(1280, 800, 100), 100);
        assert_eq!(Zoom::auto_by_density(400, 300, 263), 100);
        assert_eq!(Zoom::auto_by_density(0, 0, 263), 100);
        assert_eq!(Zoom::screen_density_percent(2.625), 263);
        assert_eq!(Zoom::screen_density_percent(0.0), 100);
        assert_eq!(Zoom::screen_density_percent(-1.0), 100);
        assert_eq!(Zoom::screen_density_percent(f64::NAN), 100);
        assert_eq!(Zoom::screen_density_percent(f64::INFINITY), 100);
    }

    #[test]
    fn escape_is_no_event_and_first_parent_result_wins_one_frame() {
        let mut state = state(true);
        assert!(state.drain_output().events.is_empty());
        state.request_result(LauncherParentResult::Keyboard);
        state.request_result(LauncherParentResult::Back);
        assert_eq!(
            state.drain_output().result,
            Some(LauncherParentResult::Keyboard)
        );
        assert_eq!(state.drain_output().result, None);
    }

    fn display_settings() -> Vec<DisplayChoice> {
        vec![
            DisplayChoice {
                id: "\\\\.\\DISPLAY1".to_owned(),
                width: 1920,
                height: 1080,
                refresh_millihertz: Some(60_000),
            },
            DisplayChoice {
                id: "\\\\.\\DISPLAY2".to_owned(),
                width: 2560,
                height: 1440,
                refresh_millihertz: Some(143_999),
            },
            DisplayChoice {
                id: "\\\\.\\DISPLAY3".to_owned(),
                width: 800,
                height: 600,
                refresh_millihertz: None,
            },
        ]
    }

    #[test]
    fn display_target_round_trips_through_its_ini_value() {
        assert_eq!(DisplayTarget::Auto.ini_value(), "");
        assert_eq!(DisplayTarget::from_ini_value(""), DisplayTarget::Auto);
        // A name the machine no longer has is kept: unplugging a screen must
        // not silently rewrite the player's choice.
        let named = DisplayTarget::Fixed("\\\\.\\DISPLAY2".to_owned());
        assert_eq!(named.ini_value(), "\\\\.\\DISPLAY2");
        assert_eq!(
            DisplayTarget::from_ini_value(named.ini_value()),
            named,
            "a retained name survives a restart"
        );
    }

    #[test]
    fn a_saved_screen_that_is_gone_still_opens_on_auto() {
        // The profile keeps a name this desktop no longer has. The face shows
        // it, so the player can see what is saved, and Auto is one row away.
        let state = OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            display_settings(),
            DisplayTarget::Fixed("\\\\.\\DISPLAY7".to_owned()),
        );
        assert_eq!(state.display_choices().len(), 4);
    }

    #[test]
    fn the_master_switch_greys_its_features_and_keeps_their_ticks() {
        use LauncherCheckboxId as C;
        let mut state = OptionsDialogState::new(
            labels(),
            LauncherOptionsValues::default(),
            Zoom::Auto,
            true,
            display_settings(),
            DisplayTarget::Auto,
        );
        assert!(!state.checkbox_enabled(C::SidebarSixTabs));
        state.set_checkbox(C::SidebarSixTabs, true);
        assert!(!state.shell_checkbox_checked(C::SidebarSixTabs), "greyed");
        state.set_checkbox(C::ExperimentalMaster, true);
        #[cfg(target_os = "android")]
        assert!(!state.checkbox_enabled(C::TouchHudCompactDrawers));
        state.set_checkbox(C::SidebarSixTabs, true);
        #[cfg(target_os = "android")]
        {
            assert!(state.checkbox_enabled(C::TouchHudCompactDrawers));
            state.set_checkbox(C::SidebarSixTabs, false);
            assert!(!state.checkbox_enabled(C::TouchHudCompactDrawers));
            assert!(state.shell_checkbox_checked(C::TouchHudCompactDrawers));
            state.set_checkbox(C::SidebarSixTabs, true);
        }
        state.set_checkbox(C::ExperimentalMaster, false);
        assert!(!state.checkbox_enabled(C::SidebarSixTabs));
        assert!(
            state.shell_checkbox_checked(C::SidebarSixTabs),
            "the tick stays"
        );
        assert!(state.checkbox_enabled(C::HdRadar), "other boxes stay live");
        // Left Support Powers bar follows the master switch, and its sub-controls
        // require both the master switch and the left bar box.
        assert!(!state.checkbox_enabled(C::LeftSupportPowerBar));
        assert!(!state.checkbox_enabled(C::LeftSupportPowerNumbers));
        assert!(!state.combo_enabled(LauncherComboId::LeftSupportPowerLayout));
        assert!(!state.combo_enabled(LauncherComboId::LeftSupportPowerScale));
        state.set_checkbox(C::ExperimentalMaster, true);
        assert!(state.checkbox_enabled(C::LeftSupportPowerBar));
        assert!(!state.checkbox_enabled(C::LeftSupportPowerNumbers));
        assert!(!state.combo_enabled(LauncherComboId::LeftSupportPowerLayout));
        state.set_checkbox(C::LeftSupportPowerBar, true);
        assert!(state.checkbox_enabled(C::LeftSupportPowerNumbers));
        assert!(state.combo_enabled(LauncherComboId::LeftSupportPowerLayout));
        assert!(state.combo_enabled(LauncherComboId::LeftSupportPowerScale));
        state.set_checkbox(C::LeftSupportPowerNumbers, true);
        state.set_checkbox(C::ExperimentalMaster, false);
        assert!(state.shell_checkbox_checked(C::LeftSupportPowerBar));
        assert!(state.shell_checkbox_checked(C::LeftSupportPowerNumbers));
        assert!(!state.checkbox_enabled(C::LeftSupportPowerNumbers));
        assert!(!state.combo_enabled(LauncherComboId::LeftSupportPowerLayout));
        // The chat box follows the master switch; its top-left list needs both
        // the master switch and the chat box, and keeps its pick.
        assert!(!state.shell_checkbox_checked(C::ChatBox), "default off");
        assert!(!state.checkbox_enabled(C::ChatBox));
        assert!(!state.combo_enabled(LauncherComboId::ChatBoxTopLeft));
        state.set_checkbox(C::ExperimentalMaster, true);
        assert!(state.checkbox_enabled(C::ChatBox));
        assert!(!state.combo_enabled(LauncherComboId::ChatBoxTopLeft));
        state.set_checkbox(C::ChatBox, true);
        assert!(state.combo_enabled(LauncherComboId::ChatBoxTopLeft));
        state.set_checkbox(C::ExperimentalMaster, false);
        assert!(state.shell_checkbox_checked(C::ChatBox), "the tick stays");
        assert!(!state.checkbox_enabled(C::ChatBox));
        assert!(!state.combo_enabled(LauncherComboId::ChatBoxTopLeft));
    }

    /// Every control is on exactly one page of the column or the in-game
    /// Experimental page: one the table leaves out could not be reached, and
    /// one listed twice would show twice. The in-game Game Controls page repeats rows of the column,

    /// Game Speed aside.
    #[test]
    fn every_control_is_on_exactly_one_page() {
        let placed: Vec<Setting> = Category::ALL
            .iter()
            .chain([&Category::Experimental])
            .flat_map(|page| page.settings())
            .collect();
        let count = |kind: fn(&Setting) -> bool| placed.iter().filter(|s| kind(s)).count();
        let boxes = LauncherCheckboxId::COUNT
            // The three end-game switches and Commander Clips stay in
            // LauncherCheckboxId for VERA.INI while hidden from the Options UI.
            - 4
            // Allow Automation is on Extensions, which only the main menu has.
            - 1
            - 2 * usize::from(!HAS_VSYNC)
            - usize::from(!HAS_HD_MAP_PREVIEWS);
        assert_eq!(count(|s| matches!(s, Setting::Checkbox(_))), boxes);
        assert!(
            !placed
                .iter()
                .any(|s| matches!(s, Setting::Checkbox(id) if id.ini_only()))
        );
        for setting in [
            Setting::List(LauncherComboId::Copilot),
            Setting::Checkbox(LauncherCheckboxId::AutomationAllowed),
        ] {
            assert!(Category::Extensions.settings().contains(&setting));
        }
        // Every slider but Game Speed and Sidebar Columns, whose slider only
        // the launcher's Enhancements page shows (`shell::launcher_pages`);
        // these pages keep its list.
        assert_eq!(
            count(|s| matches!(s, Setting::Slider(_))),
            LauncherTrackbarId::COUNT - 2
        );
        assert_eq!(
            count(|s| matches!(s, Setting::List(_))),
            // Fourteen common lists, including Font, HD Art, Left Support Power
            // bar layout & scale and the chat box's top-left messages, plus the
            // platform-dependent Graphics API and Output Device lists.
            14 + usize::from(HAS_GRAPHICS_API) + usize::from(HAS_AUDIO_OUTPUT)
        );
        for (index, setting) in placed.iter().enumerate() {
            assert!(!placed[index + 1..].contains(setting), "{setting:?}");
        }
        for setting in Category::GameControls.settings() {
            assert!(
                setting == Setting::Slider(LauncherTrackbarId::GameSpeed)
                    || placed.contains(&setting),
                "{setting:?}"
            );
        }
    }

    #[test]
    fn eva_notification_compensation_slider_emits_its_level() {
        let mut dialog = state(true);
        for level in 1..=3 {
            dialog.set_trackbar_position(LauncherTrackbarId::EvaNotificationCompensation, level);
        }
        assert_eq!(
            dialog.drain_output().events,
            vec![
                LauncherOptionsEvent::EvaNotificationCompensationChanged(1),
                LauncherOptionsEvent::EvaNotificationCompensationChanged(2),
                LauncherOptionsEvent::EvaNotificationCompensationChanged(3),
            ]
        );
    }
}
