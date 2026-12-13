//! The touch HUD shared by the browser page and the Android activity: what the
//! overlay shows, and its buttons applied through the input owners the
//! sidebar, the command bar and the keys already use.
//!
//! While an overlay plays the match uses [`layout`]: the sidebar floats on
//! the left with only its radar, there is no command bar, and the
//! battlefield takes the whole screen. The overlay draws the money, power,
//! superweapons, build lists, selection, teams and orders itself. The page
//! decides when the browser's plays; Android's plays each battle that begins
//! with the Options page's Touch Controls box on (`[VERA] TouchControls=`).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::PlatformState;
use crate::app::config::Config;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::hotkeys::HotkeyCommand;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{
    PresentationFrontend, PresentationMatch, PresentationMatchMut,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_rules::ShellRules;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::{SidebarAction, SidebarTab};

/// Disjoint presentation context for driving the touch HUD overlay.
pub struct MobileHudCtx<'a> {
    pub platform: &'a PlatformState,
    pub config: &'a Config,
    pub renderer: &'a mut RendererState,
    pub diag: &'a DiagnosticsState,
    pub frontend: PresentationFrontend<'a>,
    pub match_state: PresentationMatchMut<'a>,
    pub shell_rules: &'a ShellRules,
    pub process_assets: &'a ProcessAssets,
    pub strings: &'a Strings,
    pub sfx_player: &'a mut Option<SfxPlayer>,
    pub settings: &'a RetailOptionsProfile,
}

/// How often the overlay's state is published.
const PUBLISH_EVERY_MS: f64 = 150.0;
/// While a placing building or superweapon follows the pointer, its rectangle
/// must move with it: publish far more often than the rest of the state.
const AIM_PUBLISH_EVERY_MS: f64 = 40.0;

/// The built-in layout the overlay plays under (docs/en/interface-layout.md):
/// the radar alone at the top left over the battlefield, no command bar, and
/// no tooltips (a touch has no hover).
const LAYOUT: &str = "\
[Layouts]
Default=TouchHud

[TouchHud.Screen]
Parts=Field,Side

[TouchHud.Side]
Hold=Left
Float=yes
Parts=Radar

[TouchHud.Radar]
X=6
Y=6

[TouchHud.Field]
Parts=Messages,Timers,Banner,Powers
";

/// Where the chat and EVA lines go, in the overlay's pixels: the
/// battlefield's top left as in the original, right of the radar and under
/// the overlay's top row and hint.
const MESSAGES_DESIGN: [f64; 4] = [270.0, 100.0, 500.0, 160.0];

/// The overlay's own stage: it scales itself to the canvas by the smaller of
/// the two ratios, kept within `0.5..=1.25` (`touchHud.ts`).
const DESIGN_W: f64 = crate::app::presentation::sidebar_surface::TOUCH_HUD_DESIGN_W;
const DESIGN_H: f64 = crate::app::presentation::sidebar_surface::TOUCH_HUD_DESIGN_H;
const DESIGN_SCALE: (f64, f64) = crate::app::presentation::sidebar_surface::TOUCH_HUD_DESIGN_SCALE;

/// The sidebar's size (frame pixels per 100 sidebar pixels) that draws the
/// radar as large as the overlay around it, on a frame `frame_width` wide:
/// the overlay's scale times its radar width, in the window's pixels, over
/// the frame's zoom. `None` while the HUD is off.
pub(crate) fn sidebar_percent(
    platform: &crate::app::PlatformState,
    frame_width: u32,
) -> Option<u32> {
    crate::app::presentation::sidebar_surface::touch_hud_sidebar_percent(platform, frame_width)
}

/// The bottom of the touch HUD's dock in frame pixels: the timer lines stack
/// from the battlefield's bottom right and would otherwise sit under the dock
/// (52 dp, its buttons and margin).
pub(crate) fn dock_bottom_inset(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
) -> u32 {
    if !active() {
        return 0;
    }
    let dpr = platform.window.scale_factor().max(0.5);
    let window_h = f64::from(platform.window.inner_size().height.max(1));
    let frame_h = f64::from(renderer.render_size(screen).1.max(1));
    (52.0 * dpr * frame_h / window_h).round() as u32
}

/// Whether an overlay plays: attached, and on for this battle
/// (`touch_hud::set_enabled`).
pub(crate) fn active() -> bool {
    crate::touch_hud::active()
}

/// Whether a touch plays by the overlay's gestures: in a match, with the
/// in-game menu closed (the overlay steps aside for it, and its buttons take
/// plain taps).
pub fn gestures(screen: &GameScreen, menu_open: bool) -> bool {
    active() && *screen == GameScreen::InGame && !menu_open
}

/// The match layout while the overlay is mounted, in place of the mod's and
/// the player's.
pub(crate) fn layout(
    platform: &crate::app::PlatformState,
) -> Option<crate::ui::match_layout::MatchLayoutFile> {
    if !active() {
        return None;
    }
    // The messages' box in screen pixels: the overlay's at its scale.
    let window = platform.window.inner_size();
    let dpr = platform.window.scale_factor().max(0.5);
    let scale = (f64::from(window.width.max(1)) / dpr / DESIGN_W)
        .min(f64::from(window.height.max(1)) / dpr / DESIGN_H)
        .clamp(DESIGN_SCALE.0, DESIGN_SCALE.1)
        * dpr;
    let [x, y, w, h] = MESSAGES_DESIGN.map(|value| (value * scale).round() as i64);
    let text = format!("{LAYOUT}\n[TouchHud.Messages]\nX={x}\nY={y}\nWidth={w}\nHeight={h}\n");
    let ini = crate::rules::ini_parser::IniFile::from_bytes(text.as_bytes()).ok()?;
    Some(crate::ui::match_layout::MatchLayoutFile::from_ini(&ini))
}

/// One overlay button.
#[derive(Debug, Deserialize)]
#[serde(tag = "c", rename_all = "camelCase")]
enum Command {
    Tab {
        tab: usize,
    },
    Cameo {
        id: String,
        #[serde(default)]
        right: bool,
        #[serde(default)]
        batch: bool,
        #[serde(default)]
        endless: bool,
    },
    Super {
        section: String,
    },
    Order {
        order: String,
        /// Attack move and force fire stay armed after each order until the
        /// button is pressed again.
        #[serde(default)]
        lock: bool,
    },
    /// Place the aimed building, or fire the aimed superweapon.
    Confirm,
    /// Stop aiming a building or a superweapon.
    CancelAim,
    /// The category dock's window-fraction rect while it is shown.
    Dock {
        open: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    /// The safe area's window-fraction rect (cutout and rounded corners).
    Safe {
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    /// The production drawer's window-fraction rect while it is open.
    Drawer {
        open: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    CloseInfo,
    /// Every own unit of the info card's type, across the map.
    SelectAllType {
        id: String,
    },
    SelectObject {
        id: u64,
    },
    /// The one selected own building: `repair`, `sell` or `primary`.
    Building {
        action: String,
    },
    /// Every combatant (the key's), or only its infantry, vehicles or
    /// aircraft (`kind`: `infantry`, `vehicle`, `aircraft`).
    Combat {
        #[serde(default)]
        kind: Option<String>,
    },
    Group {
        n: usize,
        #[serde(default)]
        assign: bool,
    },
    SelectType {
        id: String,
    },
    Deselect,
    Base,
    Event,
    Menu,
    /// Send `text` as a chat line, as the chat edit and Enter do.
    Chat {
        text: String,
    },
    Repair,
    Sell,
    /// Move the camera by (`dx`, `dy`) CSS pixels of the screen: the
    /// overlay's stick, sent every frame it is held.
    Pan {
        dx: f32,
        dy: f32,
    },
}

/// When the overlay last heard, and whether a match was on then.
#[derive(Default)]
struct Published {
    at_ms: f64,
    in_game: Option<bool>,
}

/// Attack move or force fire kept armed after each order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderLock {
    AttackMove,
    ForceFire,
}

/// An aimed-mode touch captured by the radar aperture until release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AimRadarTouch {
    id: u64,
    /// Started on the online minimap image (can pan while dragged over it);
    /// false when started on the black border or an offline radar.
    can_pan: bool,
}

/// A leave request the HUD raises; the frame loop owns what it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveRequest {
    Replay,
    Watching,
}

/// The overlay's own input state: none of it is the match's.
#[derive(Default)]
struct Hud {
    /// The object a long press shows, while it lives.
    info: Option<u64>,
    /// The last tap on an own unit (wall-clock ms, its type), which a second
    /// tap on the same type within [`DOUBLE_TAP_MS`] pairs with.
    last_tap: Option<(f64, String)>,
    lock: Option<OrderLock>,
    /// A replay/watching exit waiting for the frame loop to apply.
    leave: Option<LeaveRequest>,
    /// A building or a superweapon was being aimed at the last tick.
    aiming: bool,
    /// The touch that began on the radar during aiming and still owns its
    /// gesture; cleared on its end, focus loss, or leaving aiming.
    aim_radar_touch: Option<AimRadarTouch>,
    /// The placing building's SHP bounds, by type and theater; read once.
    #[cfg(target_os = "android")]
    placement_bounds: std::collections::HashMap<(String, String, String), Option<[i32; 4]>>,
}

/// Two taps on a unit type this close select every one on the screen.
const DOUBLE_TAP_MS: f64 = 350.0;

thread_local! {
    static PUBLISHED: std::cell::RefCell<Published> = std::cell::RefCell::default();
    static HUD: std::cell::RefCell<Hud> = std::cell::RefCell::default();
}

fn request_leave(request: LeaveRequest) {
    hud(|hud| hud.leave = Some(request));
}

/// Take the HUD's pending replay/watching exit request, if any.
pub fn take_leave_request() -> Option<LeaveRequest> {
    hud(|hud| hud.leave.take())
}

fn hud<T>(f: impl FnOnce(&mut Hud) -> T) -> T {
    HUD.with(|hud| f(&mut hud.borrow_mut()))
}

/// Drop any captured aimed-radar contact when in-game pointer state resets.
pub fn cancel_aim_radar_touch() {
    hud(|hud| hud.aim_radar_touch = None);
}

/// Higher-layer dispatch emitted by a touch HUD button press for the
/// `Layer::Entry` frame loop to apply via `in_game_dispatch`.
pub enum HudDispatch {
    Sidebar(SidebarAction),
    CommandBar(usize),
    Hotkey(HotkeyCommand),
    CombatSelect { kind: Option<String> },
}

/// One deferred touch HUD step returned in queue order by [`step_next_command`].
pub enum HudStep {
    Action(HudDispatch),
    Chat(String),
    /// Synthesize a press and release of `button` at the current cursor via `input_driver`.
    Click(winit::event::MouseButton),
}

/// Drain touch HUD commands until either the queue empties or a command needs
/// `Layer::Entry` dispatch (sidebar/command-bar/hotkey/chat/click). Returns
/// `Some` for each deferred step so the caller applies it in command order
/// before calling again, then finishes the tick with [`finish_tick`].
pub fn step_next_command(ctx: &mut MobileHudCtx<'_>) -> Option<HudStep> {
    if !active() {
        return None;
    }
    let in_game = *ctx.frontend.screen == GameScreen::InGame
        && ctx.match_state.sim_runtime.runtime().is_some();
    #[cfg(target_os = "android")]
    let replay = ctx.match_state.match_diagnostics.is_replay_playback();
    #[cfg(target_os = "android")]
    let watching = !replay && ctx.match_state.as_view().is_watching();
    while let Some(line) = crate::touch_hud::take_command() {
        if !in_game {
            continue;
        }
        match serde_json::from_str::<Command>(&line) {
            // Pure overlay geometry reports keep presentation rects in sync
            // across menu opens and replays so Kotlin's dedup cache never goes stale.
            Ok(
                command @ (Command::Dock { .. } | Command::Drawer { .. } | Command::Safe { .. }),
            ) => {
                if let Some(step) = apply(ctx, command) {
                    return Some(step);
                }
            }
            #[cfg(target_os = "android")]
            Ok(_) if !gestures(ctx.frontend.screen, ctx.match_state.flags.menu_open) => {}
            #[cfg(target_os = "android")]
            Ok(command)
                if (replay || watching)
                    && !matches!(
                        &command,
                        Command::Menu
                            | Command::CloseInfo
                            | Command::Pan { .. }
                            | Command::Base
                            | Command::Event
                    ) => {}
            Ok(command) => {
                if let Some(step) = apply(ctx, command) {
                    return Some(step);
                }
            }
            Err(error) => log::warn!("Touch HUD: bad command {line}: {error}"),
        }
    }
    None
}

/// Complete the touch HUD frame update after all queued commands have been
/// drained and applied via [`step_next_command`]. Returns `true` when a held
/// long press started a selection box and the caller should dispatch a left
/// mouse press at the current cursor via `input_driver`.
pub fn finish_tick(ctx: &mut MobileHudCtx<'_>) -> bool {
    if !active() {
        ctx.match_state
            .match_presentation
            .sidebar_mut()
            .touch_hud_rects_mut()
            .clear();
        return false;
    }
    let in_game = *ctx.frontend.screen == GameScreen::InGame
        && ctx.match_state.sim_runtime.runtime().is_some();
    let mut begin_held_box_press = false;
    if in_game {
        draw_pictures(ctx.process_assets, ctx.match_state.sim_runtime);
        if !cfg!(target_os = "android")
            || gestures(ctx.frontend.screen, ctx.match_state.flags.menu_open)
        {
            begin_held_box_press = poll_long_press(ctx);
        }
        keep_modes(ctx);
    } else {
        hud(|hud| *hud = Hud::default());
        ctx.match_state
            .match_presentation
            .sidebar_mut()
            .touch_hud_rects_mut()
            .clear();
    }
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as f64;
    // Only Android's overlay moves its keys with `aimAt`; the browser page
    // keeps the usual rate.
    let publish_every =
        if cfg!(target_os = "android") && ctx.match_state.input.targeting_mode().is_some() {
            AIM_PUBLISH_EVERY_MS
        } else {
            PUBLISH_EVERY_MS
        };
    let due = PUBLISHED.with(|published| {
        let mut published = published.borrow_mut();
        #[cfg(target_os = "android")]
        if !in_game && published.in_game == Some(true) {
            crate::touch_hud::clear_match_pictures();
        }
        let due = published.in_game != Some(in_game) || now - published.at_ms >= publish_every;
        if due {
            *published = Published {
                at_ms: now,
                in_game: Some(in_game),
            };
        }
        due
    });
    if !due {
        return begin_held_box_press;
    }
    let snapshot = if in_game {
        snapshot(ctx)
    } else {
        json!({ "v": crate::touch_hud::PROTOCOL, "inGame": false })
    };
    crate::touch_hud::publish(snapshot.to_string());
    begin_held_box_press
}

fn apply(ctx: &mut MobileHudCtx<'_>, command: Command) -> Option<HudStep> {
    match command {
        Command::Tab { tab } => {
            let selected = if ctx.settings.effective_six_tabs() {
                SidebarTab::all_six().get(tab).copied()
            } else {
                SidebarTab::all().get(tab).copied()
            };
            return selected
                .map(|tab| HudStep::Action(HudDispatch::Sidebar(SidebarAction::SelectTab(tab))));
        }
        Command::Cameo {
            id,
            right,
            batch,
            endless,
        } => {
            if ctx.match_state.is_input_locked() || ctx.match_state.paused() {
                return None;
            }
            // The floating radar layout has no visible desktop grid. Read
            // exactly the same strips as the drawer, refreshed on the press.
            let items = live_strip_items(&mut ctx.match_state);
            let rules = &ctx.match_state.sim_runtime.presentation()?.resources.rules;
            let item = items.into_iter().find(|item| {
                !item.is_superweapon
                    && crate::render::sidebar_cameo_atlas::touch_cameo_id(
                        rules,
                        item.queue_category.object_category(),
                        &item.type_id,
                    )
                    .as_deref()
                        == Some(id.as_str())
            })?;
            let category = item.queue_category;
            let id = item.type_id;
            if batch || endless {
                if right || batch == endless || !ctx.settings.shift_queue() {
                    return None;
                }
                let stopping = endless
                    && ctx
                        .match_state
                        .input
                        .build_repeat()
                        .is_repeating(&id, item.queue_category);
                if !crate::app::input::build_repeat::accepts_hud_quantity(
                    category,
                    item.enabled,
                    item.at_build_limit,
                    item.is_on_hold,
                    stopping,
                ) {
                    return None;
                }
            }
            let tab = SidebarTab::for_category_in_mode(category, ctx.settings.effective_six_tabs());
            ctx.match_state
                .match_presentation
                .sidebar_mut()
                .set_active_tab(tab);
            return Some(HudStep::Action(HudDispatch::Sidebar(
                SidebarAction::CameoPress {
                    type_id: id,
                    category: item.queue_category,
                    right,
                    shift: batch,
                    endless,
                    at_build_limit: item.at_build_limit,
                },
            )));
        }
        Command::Super { section } => {
            return Some(HudStep::Action(HudDispatch::Sidebar(
                SidebarAction::SuperWeaponPress {
                    section,
                    right: false,
                },
            )));
        }
        Command::Order { order, lock } => {
            let wanted = match order.as_str() {
                "attackMove" => Some(OrderLock::AttackMove),
                "forceFire" => Some(OrderLock::ForceFire),
                _ => None,
            };
            if let Some(mode) = wanted {
                let input = &mut ctx.match_state.input;
                let armed = match mode {
                    OrderLock::AttackMove => {
                        input.queued_order_mode() == crate::app::types::OrderMode::AttackMove
                    }
                    OrderLock::ForceFire => input.touch_force_fire(),
                };
                // A press on the armed button disarms it, locked or not.
                let disarm = !lock && (armed || hud(|hud| hud.lock == Some(mode)));
                hud(|hud| hud.lock = (lock && !disarm).then_some(mode));
                input.reset_order_latches();
                if !disarm {
                    match mode {
                        OrderLock::AttackMove => {
                            input.set_queued_order_mode(crate::app::types::OrderMode::AttackMove);
                        }
                        OrderLock::ForceFire => input.set_touch_force_fire(true),
                    }
                }
                return None;
            }
            let bar = match order.as_str() {
                "attackMove" => Some(5),
                "guard" => Some(6),
                "deploy" => Some(4),
                "stop" => Some(8),
                _ => None,
            };
            if let Some(bar) = bar {
                ctx.match_state.input.set_touch_force_fire(false);
                return Some(HudStep::Action(HudDispatch::CommandBar(bar)));
            } else if order == "scatter" {
                return Some(HudStep::Action(HudDispatch::Hotkey(
                    HotkeyCommand::ScatterObject,
                )));
            } else if order == "follow" {
                return Some(HudStep::Action(HudDispatch::Hotkey(HotkeyCommand::Follow)));
            } else if order == "formation" {
                return Some(HudStep::Action(HudDispatch::Hotkey(
                    HotkeyCommand::FormationLine,
                )));
            }
        }
        Command::Combat { kind } => {
            return Some(HudStep::Action(HudDispatch::CombatSelect { kind }));
        }
        Command::Group { n, assign } if n < 10 => {
            return Some(HudStep::Action(HudDispatch::Hotkey(if assign {
                HotkeyCommand::TeamCreate(n)
            } else {
                HotkeyCommand::TeamSelect(n)
            })));
        }
        Command::Group { .. } => {}
        Command::SelectType { id } => select_type(ctx, &id),
        Command::Deselect => {
            hud(|hud| hud.lock = None);
            ctx.match_state.input.reset_order_latches();
            let mut sounds = UiSounds::default();
            let mut sel_ctx = ctx.match_state.selection_ctx(
                ctx.platform,
                ctx.renderer,
                ctx.diag,
                ctx.frontend,
                ctx.shell_rules,
                ctx.settings,
            );
            crate::app::input::dispatch::unselect_all(&mut sel_ctx, &mut sounds);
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
        Command::Base => {
            return Some(HudStep::Action(HudDispatch::Hotkey(
                HotkeyCommand::CenterBase,
            )));
        }
        Command::Event => {
            return Some(HudStep::Action(HudDispatch::Hotkey(
                HotkeyCommand::CenterOnRadarEvent,
            )));
        }
        Command::Menu => {
            if ctx.match_state.match_diagnostics.is_replay_playback() {
                request_leave(LeaveRequest::Replay);
            } else if ctx.match_state.as_view().is_watching() {
                request_leave(LeaveRequest::Watching);
            } else {
                return Some(HudStep::Action(HudDispatch::Hotkey(HotkeyCommand::Options)));
            }
        }
        Command::Chat { text } => return Some(HudStep::Chat(text)),
        Command::Repair => {
            return Some(HudStep::Action(HudDispatch::Sidebar(
                SidebarAction::ToggleRepairMode,
            )));
        }
        Command::Sell => {
            return Some(HudStep::Action(HudDispatch::Sidebar(
                SidebarAction::ToggleSellMode,
            )));
        }
        Command::Confirm => {
            if ctx.match_state.input.targeting_mode().is_some() {
                return Some(HudStep::Click(winit::event::MouseButton::Left));
            }
        }
        Command::Drawer { open, x, y, w, h } => {
            ctx.match_state
                .match_presentation
                .sidebar_mut()
                .touch_hud_rects_mut()
                .set_drawer(open, x, y, w, h);
        }
        Command::Dock { open, x, y, w, h } => {
            ctx.match_state
                .match_presentation
                .sidebar_mut()
                .touch_hud_rects_mut()
                .set_dock(open, x, y, w, h);
        }
        Command::Safe { x, y, w, h } => {
            ctx.match_state
                .match_presentation
                .sidebar_mut()
                .touch_hud_rects_mut()
                .set_safe(x, y, w, h);
        }
        Command::CancelAim => {
            if ctx.match_state.input.targeting_mode().is_some() {
                return Some(HudStep::Click(winit::event::MouseButton::Right));
            }
        }
        Command::CloseInfo => hud(|hud| hud.info = None),
        Command::SelectAllType { id } => {
            hud(|hud| hud.info = None);
            select_all_type(ctx, &id);
        }
        Command::SelectObject { id } => {
            hud(|hud| hud.info = None);
            select(ctx, vec![id]);
        }
        Command::Building { action } => building_order(ctx, &action),
        Command::Pan { dx, dy } if dx.is_finite() && dy.is_finite() => {
            let scale = ctx.platform.window.scale_factor() as f32;
            crate::app::input::camera::pan_window_pixels(
                ctx.match_state.input,
                ctx.renderer.frame_scale(ctx.frontend.screen),
                dx * scale,
                dy * scale,
            );
        }
        Command::Pan { .. } => {}
    }
    None
}

/// Keep only the selected objects of one type.
fn select_type(ctx: &mut MobileHudCtx<'_>, type_name: &str) {
    let selected = crate::app::input::dispatch::selected_in_order(
        ctx.match_state.input,
        ctx.match_state.sim_runtime,
        crate::app::shell_rules::active_rules(
            ctx.frontend.rules_source,
            ctx.shell_rules,
            ctx.match_state.sim_runtime.rules(),
        ),
    );
    let Some(sim) = ctx
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let keep: Vec<u64> = selected
        .into_iter()
        .filter(|&id| {
            sim.entities().get(id).is_some_and(|entity| {
                sim.interner()
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(type_name)
            })
        })
        .collect();
    if keep.is_empty() {
        return;
    }
    select(ctx, keep);
}

/// Replace the selection with `ids`.
fn select(ctx: &mut MobileHudCtx<'_>, ids: Vec<u64>) {
    let mut sounds = UiSounds::default();
    let mut sel_ctx = ctx.match_state.selection_ctx(
        ctx.platform,
        ctx.renderer,
        ctx.diag,
        ctx.frontend,
        ctx.shell_rules,
        ctx.settings,
    );
    crate::app::input::dispatch::queue_selection_snapshot_command(
        &mut sel_ctx,
        &mut sounds,
        ids,
        false,
    );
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

/// Keep only the selected objects of one kind: `infantry`, `vehicle` or
/// `aircraft`.
pub fn keep_category(ctx: &mut MobileHudCtx<'_>, kind: &str) {
    use crate::map::entities::EntityCategory;
    let category = match kind {
        "infantry" => EntityCategory::Infantry,
        "vehicle" => EntityCategory::Unit,
        "aircraft" => EntityCategory::Aircraft,
        _ => return,
    };
    let selected = crate::app::input::dispatch::selected_in_order(
        ctx.match_state.input,
        ctx.match_state.sim_runtime,
        crate::app::shell_rules::active_rules(
            ctx.frontend.rules_source,
            ctx.shell_rules,
            ctx.match_state.sim_runtime.rules(),
        ),
    );
    let Some(sim) = ctx
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let keep: Vec<u64> = selected
        .into_iter()
        .filter(|&id| {
            sim.entities()
                .get(id)
                .is_some_and(|entity| entity.category() == category)
        })
        .collect();
    select(ctx, keep);
}

/// Every own unit of `type_name` the player may select, across the map.
fn select_all_type(ctx: &mut MobileHudCtx<'_>, type_name: &str) {
    let Some(runtime) = ctx.match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let control = sim.control_projection();
    let rules = crate::app::shell_rules::active_rules(
        ctx.frontend.rules_source,
        ctx.shell_rules,
        ctx.match_state.sim_runtime.rules(),
    );
    let ids: Vec<u64> = sim
        .entities()
        .iter_with_core()
        .filter(|&(_, entity, core)| {
            sim.interner()
                .resolve(entity.type_ref())
                .eq_ignore_ascii_case(type_name)
                && control.can_select(entity.owner())
                && crate::app::input::entity_pick::is_local_player_selectable_object(
                    sim.interner(),
                    &control,
                    rules,
                    entity,
                    core.status(),
                    core.health(),
                )
        })
        .map(|(id, _, _)| id)
        .collect();
    if !ids.is_empty() {
        select(ctx, ids);
    }
}

/// The one selected object when it is an own building.
fn selected_building(
    frontend: PresentationFrontend<'_>,
    match_state: PresentationMatch<'_>,
    shell_rules: &ShellRules,
) -> Option<u64> {
    let selected = crate::app::input::dispatch::selected_in_order(
        match_state.input,
        match_state.sim_runtime,
        crate::app::shell_rules::active_rules(
            frontend.rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    let [id] = selected[..] else {
        return None;
    };
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let owner =
        crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)?;
    let entity = sim.entities().get(id)?;
    (entity.category() == crate::map::entities::EntityCategory::Structure
        && sim.interner().get(&owner) == Some(entity.owner()))
    .then_some(id)
}

/// Repair, sell or make primary the selected own building, as its sidebar
/// mode's click or the primary click sends it.
fn building_order(ctx: &mut MobileHudCtx<'_>, action: &str) {
    use crate::sim::command::Command as SimCommand;
    let Some(entity_id) =
        selected_building(ctx.frontend, ctx.match_state.as_view(), ctx.shell_rules)
    else {
        return;
    };
    let payload = match action {
        "repair" => SimCommand::ToggleRepair { entity_id },
        "sell" => SimCommand::SellBuilding { entity_id },
        "primary" => SimCommand::TogglePrimaryFactory { entity_id },
        _ => return,
    };
    let Some(owner) =
        crate::app::input::commands::preferred_command_owner(ctx.match_state.sim_runtime)
    else {
        return;
    };
    let mut sounds = UiSounds::default();
    ctx.match_state.schedule_command(
        ctx.platform,
        ctx.renderer,
        ctx.diag,
        ctx.frontend,
        ctx.shell_rules,
        &mut sounds,
        ctx.settings,
        &owner,
        payload,
    );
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

/// Each tick: a locked order mode is armed again after the order it gave, and
/// a building or a superweapon starts its aim at the middle of the screen.
fn keep_modes(ctx: &mut MobileHudCtx<'_>) {
    let input = &mut ctx.match_state.input;
    match hud(|hud| hud.lock) {
        Some(OrderLock::AttackMove) => {
            input.set_queued_order_mode(crate::app::types::OrderMode::AttackMove);
        }
        Some(OrderLock::ForceFire) => input.set_touch_force_fire(true),
        None => {}
    }
    let aiming = input.targeting_mode().is_some();
    if aiming && !hud(|hud| hud.aiming) {
        let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
            ctx.platform,
            ctx.renderer,
            ctx.frontend.screen,
            ctx.match_state.match_presentation.sidebar_layout_spec(),
            ctx.settings,
        );
        ctx.match_state
            .input
            .set_cursor_position(x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0);
    }
    hud(|hud| {
        hud.aiming = aiming;
        if !aiming {
            hud.aim_radar_touch = None;
        }
    });
}

/// While a building or a superweapon is aimed, a finger moves the aim on the
/// battlefield; a minimap tap centres the camera and puts the pending target
/// at the battlefield's centre for the overlay's Confirm button.
pub fn aim_touch(
    ctx: &mut MobileHudCtx<'_>,
    touch: &winit::event::Touch,
    mut output: crate::app::input::touch::TouchOutput,
) -> crate::app::input::touch::TouchOutput {
    if !gestures(ctx.frontend.screen, ctx.match_state.flags.menu_open)
        || ctx.match_state.input.targeting_mode().is_none()
        || ctx.match_state.paused()
        || ctx.match_state.is_input_locked()
    {
        hud(|hud| hud.aim_radar_touch = None);
        return output;
    }
    let touch_id = touch.id;
    let phase = touch.phase;
    let ended = matches!(
        phase,
        winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled
    );
    let location = (touch.location.x as f32, touch.location.y as f32);
    let mut captured = hud(|hud| hud.aim_radar_touch);
    if let Some(active_capture) = captured {
        // Drop a capture left behind by a missed end/focus loss without
        // disturbing a live radar hold when a second finger touches down.
        let stale = (phase == winit::event::TouchPhase::Started && active_capture.id == touch_id)
            || (active_capture.id != touch_id
                && !ctx
                    .match_state
                    .input
                    .touch_mapper()
                    .tracks_finger(active_capture.id));
        if stale {
            hud(|hud| hud.aim_radar_touch = None);
            captured = None;
        }
    }
    if let Some(captured) = captured {
        if captured.id == touch_id {
            // This contact began on the radar. If it started on the online
            // minimap image, its moves keep the camera and the pending target
            // following the finger while it stays on the minimap; sliding off
            // the edge (or starting on the black border or an offline radar)
            // changes neither.
            if captured.can_pan && phase == winit::event::TouchPhase::Moved {
                let old = (
                    ctx.match_state.input.cursor_x(),
                    ctx.match_state.input.cursor_y(),
                );
                ctx.match_state.input.set_cursor_from_window(
                    location,
                    ctx.renderer.tactical_zoom(ctx.frontend.screen),
                    ctx.platform.confines_pointer(),
                );
                let rules_source = ctx.frontend.rules_source;
                let over = crate::app::presentation::sidebar_render::is_cursor_over_minimap(
                    ctx.platform,
                    ctx.renderer,
                    ctx.frontend.screen,
                    ctx.match_state.sim_runtime,
                    ctx.match_state.input,
                    ctx.match_state.match_presentation,
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        ctx.shell_rules,
                        ctx.match_state.sim_runtime.rules(),
                    ),
                    ctx.settings,
                );
                if over {
                    ctx.match_state.centre_view_from_minimap_cursor(
                        ctx.platform,
                        ctx.renderer,
                        ctx.frontend.screen,
                        rules_source,
                        ctx.shell_rules,
                        ctx.settings,
                    );
                    let (vx, vy, vw, vh) = crate::app::input::camera::tactical_viewport_px(
                        ctx.platform,
                        ctx.renderer,
                        ctx.frontend.screen,
                        ctx.match_state.match_presentation.sidebar_layout_spec(),
                        ctx.settings,
                    );
                    ctx.match_state
                        .input
                        .set_cursor_position(vx as f32 + vw as f32 / 2.0, vy as f32 + vh as f32 / 2.0);
                    let (input, world) = ctx.match_state.camera_mut();
                    crate::app::input::camera::update_building_placement_preview(
                        ctx.platform,
                        ctx.renderer,
                        ctx.frontend.screen,
                        input,
                        world,
                        rules_source,
                        ctx.shell_rules,
                        ctx.settings,
                        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                    );
                } else {
                    ctx.match_state.input.set_cursor_position(old.0, old.1);
                }
            }
            swallow(&mut output);
            if ended {
                hud(|hud| hud.aim_radar_touch = None);
            }
            return output;
        }
        // Another finger while the radar touch is held is not the radar
        // gesture and must not move the target, pan, or pinch either.
        swallow(&mut output);
        return output;
    }
    let lone_tracked = !ended
        && ctx.match_state.input.touch_mapper().tracks_finger(touch_id)
        && ctx.match_state.input.touch_mapper().tracked_count() == 1;
    if !lone_tracked {
        drop_aim_clicks(&mut output);
        return output;
    }
    let old_cursor = (
        ctx.match_state.input.cursor_x(),
        ctx.match_state.input.cursor_y(),
    );
    ctx.match_state.input.set_cursor_from_window(
        location,
        ctx.renderer.tactical_zoom(ctx.frontend.screen),
        ctx.platform.confines_pointer(),
    );
    let rules_source = ctx.frontend.rules_source;
    let rules = crate::app::shell_rules::active_rules(
        rules_source,
        ctx.shell_rules,
        ctx.match_state.sim_runtime.rules(),
    );
    let over_gadget = crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        ctx.platform,
        ctx.renderer,
        ctx.frontend.screen,
        ctx.match_state.sim_runtime,
        ctx.match_state.input,
        ctx.match_state.match_presentation,
        rules,
        ctx.settings,
    );
    let over_minimap = over_gadget
        && crate::app::presentation::sidebar_render::is_cursor_over_minimap(
            ctx.platform,
            ctx.renderer,
            ctx.frontend.screen,
            ctx.match_state.sim_runtime,
            ctx.match_state.input,
            ctx.match_state.match_presentation,
            rules,
            ctx.settings,
        );
    if over_gadget {
        if phase == winit::event::TouchPhase::Started {
            hud(|hud| {
                hud.aim_radar_touch = Some(AimRadarTouch {
                    id: touch_id,
                    can_pan: over_minimap,
                });
            });
            if over_minimap {
                ctx.match_state.centre_view_from_minimap_cursor(
                    ctx.platform,
                    ctx.renderer,
                    ctx.frontend.screen,
                    rules_source,
                    ctx.shell_rules,
                    ctx.settings,
                );
                let (vx, vy, vw, vh) = crate::app::input::camera::tactical_viewport_px(
                    ctx.platform,
                    ctx.renderer,
                    ctx.frontend.screen,
                    ctx.match_state.match_presentation.sidebar_layout_spec(),
                    ctx.settings,
                );
                ctx.match_state
                    .input
                    .set_cursor_position(vx as f32 + vw as f32 / 2.0, vy as f32 + vh as f32 / 2.0);
                let (input, world) = ctx.match_state.camera_mut();
                crate::app::input::camera::update_building_placement_preview(
                    ctx.platform,
                    ctx.renderer,
                    ctx.frontend.screen,
                    input,
                    world,
                    rules_source,
                    ctx.shell_rules,
                    ctx.settings,
                    crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                );
            } else {
                // Starting on the black border or an offline radar captures
                // the contact without moving the camera or pending target.
                ctx.match_state
                    .input
                    .set_cursor_position(old_cursor.0, old_cursor.1);
            }
        } else {
            // A battlefield drag that merely crosses the radar must not jump
            // the camera or move the preview onto the radar.
            ctx.match_state
                .input
                .set_cursor_position(old_cursor.0, old_cursor.1);
        }
        swallow(&mut output);
        return output;
    }
    // Off the radar, leave cursor movement to `output`'s own `CursorMoved`
    // and hold back clicks for the overlay's Confirm button.
    ctx.match_state
        .input
        .set_cursor_position(old_cursor.0, old_cursor.1);
    drop_aim_clicks(&mut output);
    output
}

fn swallow(output: &mut crate::app::input::touch::TouchOutput) {
    for event in &mut output.events {
        *event = None;
    }
    output.tapped = false;
    output.held = false;
    output.pinch = None;
}

fn drop_aim_clicks(output: &mut crate::app::input::touch::TouchOutput) {
    for event in &mut output.events {
        if matches!(event, Some(winit::event::WindowEvent::MouseInput { .. })) {
            *event = None;
        }
    }
    output.tapped = false;
}

/// The object under the cursor, when the player can see it.
fn object_under_cursor(
    config: &Config,
    frontend: PresentationFrontend<'_>,
    match_state: PresentationMatch<'_>,
    shell_rules: &ShellRules,
) -> Option<u64> {
    match_state
        .cursor_hover_object(
            config,
            crate::app::shell_rules::active_rules(
                frontend.rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
        )?
        .techno()
        .map(|target| target.stable_id)
}

/// Draw the cameos the overlay asked for.
fn draw_pictures(
    process_assets: &ProcessAssets,
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
) {
    let wanted = crate::touch_hud::take_wanted_pictures();
    if wanted.is_empty() {
        return;
    }
    let (Some(assets), Some(runtime)) = (process_assets.manager(), sim_runtime.runtime()) else {
        return;
    };
    let palette = crate::app::presentation::sidebar_surface::load_sidebar_cameo_palette(assets);
    for id in wanted {
        let picture = palette.as_ref().and_then(|palette| {
            crate::render::sidebar_cameo_atlas::cameo_picture(
                &id,
                assets,
                &runtime.resources.rules,
                palette,
            )
        });
        crate::touch_hud::keep_picture(id, picture);
    }
}

/// A finger resting without a move reaches the long press here, from the
/// frame service: the same answer as a held touch (`handler`), returning
/// `true` when the select box's left press should be given straight to the
/// mouse input.
fn poll_long_press(ctx: &mut MobileHudCtx<'_>) -> bool {
    if ctx.match_state.input.targeting_mode().is_some()
        || hud(|hud| hud.aim_radar_touch.is_some())
    {
        return false;
    }
    let now = crate::util::time::Instant::now();
    let Some(origin) = ctx.match_state.input.touch_mapper_mut().poll_held(now) else {
        return false;
    };
    ctx.match_state.input.set_cursor_from_window_in_screen(
        ctx.platform,
        ctx.renderer,
        ctx.frontend.screen,
        origin.x as f32,
        origin.y as f32,
    );
    if long_press(ctx) {
        ctx.match_state.input.touch_mapper_mut().end_held();
        return false;
    }
    // The mapper's own events would only move the cursor there and press.
    let _ = ctx
        .match_state
        .input
        .touch_mapper_mut()
        .begin_held_box(winit::event::DeviceId::dummy());
    true
}

/// A long press: the object under it gets an info card (true); on empty
/// ground the caller draws the select box (false). Aiming, it does nothing.
pub fn long_press(ctx: &MobileHudCtx<'_>) -> bool {
    if crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        ctx.platform,
        ctx.renderer,
        ctx.frontend.screen,
        ctx.match_state.sim_runtime,
        ctx.match_state.input,
        ctx.match_state.match_presentation,
        crate::app::shell_rules::active_rules(
            ctx.frontend.rules_source,
            ctx.shell_rules,
            ctx.match_state.sim_runtime.rules(),
        ),
        ctx.settings,
    ) {
        return true;
    }
    if ctx.match_state.input.targeting_mode().is_some() {
        return true;
    }
    match object_under_cursor(
        ctx.config,
        ctx.frontend,
        ctx.match_state.as_view(),
        ctx.shell_rules,
    ) {
        Some(id) => {
            hud(|hud| hud.info = Some(id));
            true
        }
        None => false,
    }
}

/// A tap that clicked: a second one on the same own unit type soon after
/// selects every one of them on the screen.
/// Returns `true` when the tap completed a double tap on a friendly unit and
/// the caller should run TypeSelect.
pub fn tapped(ctx: &MobileHudCtx<'_>) -> bool {
    if crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        ctx.platform,
        ctx.renderer,
        ctx.frontend.screen,
        ctx.match_state.sim_runtime,
        ctx.match_state.input,
        ctx.match_state.match_presentation,
        crate::app::shell_rules::active_rules(
            ctx.frontend.rules_source,
            ctx.shell_rules,
            ctx.match_state.sim_runtime.rules(),
        ),
        ctx.settings,
    ) {
        return false;
    }
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as f64;
    let own_type = object_under_cursor(
        ctx.config,
        ctx.frontend,
        ctx.match_state.as_view(),
        ctx.shell_rules,
    )
    .and_then(|id| {
        let sim = &ctx.match_state.sim_runtime.runtime()?.simulation;
        let owner =
            crate::app::input::commands::preferred_local_owner_name(ctx.match_state.sim_runtime)?;
        let entity = sim.entities().get(id)?;
        (entity.category() != crate::map::entities::EntityCategory::Structure
            && sim.interner().get(&owner) == Some(entity.owner()))
        .then(|| sim.interner().resolve(entity.type_ref()).to_owned())
    });
    hud(|hud| {
        let double = own_type.as_ref().is_some_and(|kind| {
            hud.last_tap
                .as_ref()
                .is_some_and(|(at, last)| now - at <= DOUBLE_TAP_MS && last == kind)
        });
        hud.last_tap = if double {
            None
        } else {
            own_type.map(|kind| (now, kind))
        };
        double
    })
}

/// Where the newest attack on the player's base or harvesters is, as
/// fractions of the frame (off the screen when below 0 or above 1).
fn attack_fraction(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
) -> Option<[f32; 2]> {
    let (rx, ry) = match_state
        .match_presentation
        .radar()
        .minimap()?
        .newest_attack_cell()?;
    let z = match_state
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level);
    let (wx, wy) = crate::app::input::camera::cell_centre_world_point(rx, ry, z);
    let input = match_state.input;
    let (w, h) = renderer.render_size(screen);
    Some([
        (wx - input.camera_x()) * input.zoom_level() / w.max(1) as f32,
        (wy - input.camera_y()) * input.zoom_level() / h.max(1) as f32,
    ])
}

/// The radar's map picture as fractions of the frame (`x, y, w, h`), where a
/// one-finger drag stays the radar's own and the overlay leaves room.
pub(crate) fn radar_fraction(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
) -> Option<[f32; 4]> {
    let spec = presentation.sidebar_layout_spec();
    let frame = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        spec,
    );
    let rect = presentation.radar_aperture(frame)?;
    let (w, h) = frame.frame_size();
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    Some([rect.x / w, rect.y / h, rect.w / w, rect.h / h])
}

/// The part of the floating column the screen shows while the overlay is on:
/// the radar's map aperture in `frame`'s pixels, without expanding into the
/// surrounding housing bezel (`composite_area` scales it to target pixels and
/// frames it with the touch HUD's rounded border). `None` while the HUD is off,
/// so the whole column is copied.
pub(crate) fn column_copy_area(
    presentation: &MatchPresentationState,
    frame: crate::ui::sidebar::SidebarFrame,
) -> Option<crate::ui::sidebar::Rect> {
    if !active() {
        return None;
    }
    presentation.radar_aperture(frame)
}

/// Resolve the software cursor id used to size a superweapon's `aimAt`
/// rectangle. Prefer the live `shown_cursor()` (which includes Ares custom
/// cursors and `NoForceShield`), falling back to the armed superweapon's
/// `Action=` cursor when `targeting_mode` is still armed on a frame whose
/// cursor feedback is momentarily absent or overridden.
#[cfg(target_os = "android")]
fn super_weapon_aim_cursor_id(
    input: &crate::app::input::state::MatchInputState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<crate::app::types::CursorId> {
    if let Some(crate::app::types::CursorFeedbackKind::SuperWeaponTarget(id)) = input.shown_cursor()
    {
        return Some(id);
    }
    let Some(crate::app::types::TargetingMode::SuperWeapon(section)) =
        input.targeting_mode()
    else {
        return None;
    };
    Some(
        rules
            .and_then(|r| r.super_weapon(section))
            .and_then(|sw| sw.action.as_deref())
            .and_then(crate::app::input::cursor::super_weapon_cursor_id)
            .unwrap_or(crate::app::types::CursorId::Default),
    )
}

/// Where the building being placed shows on screen, as window fractions:
/// `x/y/w/h` for its SHP's render bounds and `fieldX/Y/W/H` for the
/// battlefield, so the overlay can decide whether the confirm keys fit above
/// it. None while no building is placed, or when the art gives no bounds.
/// Android's overlay alone reads it; the browser page ignores `aimAt`.
#[cfg(target_os = "android")]
fn aim_at(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    process_assets: &ProcessAssets,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> Option<Value> {
    let input = match_state.input;
    let presentation = match_state.match_presentation;
    let frame_scale = renderer.frame_scale(screen);
    let rect = if let Some(id) = super_weapon_aim_cursor_id(input, rules) {
        // The superweapon targeting icon is the software cursor itself.
        let cursor = presentation.atlases().software_cursor()?;
        let sequence = cursor.get(id)?;
        let frame = sequence.frames.first()?;
        crate::app::presentation::placement_geometry::cursor_window_rect(
            (input.cursor_x(), input.cursor_y()),
            sequence.hotspot,
            (frame.width, frame.height),
            frame_scale,
        )
    } else {
        let preview = input.building_placement_preview()?;
        let type_id = input.armed_building_type()?;
        let rules = rules?;
        let assets = process_assets.manager()?;
        let key = (
            type_id.to_owned(),
            presentation.map_view().theater_name().to_owned(),
            presentation.map_view().theater_ext().to_owned(),
        );
        let bounds = hud(|hud| {
            if let Some(bounds) = hud.placement_bounds.get(&key) {
                return *bounds;
            }
            let bounds = crate::app::presentation::placement_geometry::building_bounds(
                assets,
                rules,
                type_id,
                presentation.map_view().theater_name(),
                presentation.map_view().theater_ext(),
            );
            hud.placement_bounds.insert(key, bounds);
            bounds
        })?;
        crate::app::presentation::placement_geometry::window_rect(
            preview,
            bounds,
            (input.camera_x(), input.camera_y()),
            input.zoom_level(),
            frame_scale,
            high_terrain,
        )?
    };
    let (width, height) = renderer.composition_size(screen);
    let (width, height) = (width.max(1), height.max(1));
    let (field_x, field_y, field_w, field_h) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
        settings,
    );
    let fraction = |value: f32, total: u32| value / total as f32;
    Some(json!({
        "x": fraction(rect[0], width),
        "y": fraction(rect[1], height),
        "w": fraction(rect[2], width),
        "h": fraction(rect[3], height),
        "fieldX": fraction(field_x as f32 * frame_scale, width),
        "fieldY": fraction(field_y as f32 * frame_scale, height),
        "fieldW": fraction(field_w as f32 * frame_scale, width),
        "fieldH": fraction(field_h as f32 * frame_scale, height),
    }))
}

fn snapshot(ctx: &mut MobileHudCtx<'_>) -> Value {
    let (items, supers) = strip_items(&mut ctx.match_state, ctx.settings);
    let frontend = ctx.frontend;
    let match_view = ctx.match_state.as_view();
    let input = match_view.input;
    let presentation = match_view.match_presentation;
    let csf = ctx.strings.table();
    let active_rules = crate::app::shell_rules::active_rules(
        frontend.rules_source,
        ctx.shell_rules,
        match_view.sim_runtime.rules(),
    );
    let side = crate::app::presentation::sidebar_render::touch_hud_side(
        match_view.sim_runtime,
        active_rules,
    );

    let aim = input.targeting_mode().map(|mode| match mode {
        crate::app::types::TargetingMode::BuildingPlacement(_) => "building",
        crate::app::types::TargetingMode::SuperWeapon(_) => "super",
    });
    let lock = hud(|hud| hud.lock).map(|lock| match lock {
        OrderLock::AttackMove => "attackMove",
        OrderLock::ForceFire => "forceFire",
    });
    let factory_ready = items.iter().any(|item| {
        item.get("tab")
            .and_then(Value::as_u64)
            .is_some_and(|tab| tab <= 1)
            && item.get("ready") == Some(&Value::Bool(true))
    });
    let super_ready = supers.iter().any(|item| {
        item.get("ready") == Some(&Value::Bool(true))
            && item.get("online") == Some(&Value::Bool(true))
    });
    let mut out = json!({
        "v": crate::touch_hud::PROTOCOL,
        "factoryReady": factory_ready,
        "superReady": super_ready,
        "lang": crate::i18n::selected_language(),
        "side": side,
        "inGame": true,
        "menu": match_view.flags.menu_open,
        "aim": aim,
        "orderLock": lock,
        "attackMove": input.queued_order_mode() == crate::app::types::OrderMode::AttackMove,
        "forceFire": input.touch_force_fire(),
        "repair": presentation.sidebar().gadgets().repair_mode_on,
        "sell": presentation.sidebar().gadgets().sell_mode_on,
    });
    #[cfg(target_os = "android")]
    {
        out["cameraStick"] = json!(ctx.settings.touch_camera_stick());
        if ctx.settings.shift_queue() {
            out["batchCount"] = json!(ctx.settings.shift_queue_count());
        }
        if let Some(aim_at) = aim_at(
            ctx.platform,
            ctx.renderer,
            frontend.screen,
            match_view,
            ctx.process_assets,
            active_rules,
            ctx.settings,
            ctx.config.high_terrain_building_lift(),
        ) {
            out["aimAt"] = aim_at;
        }
        out["replay"] = json!(match_view.match_diagnostics.is_replay_playback());
        out["watching"] = json!(match_view.is_watching());
    }

    if let Some(view) = presentation.sidebar().projection().view() {
        out["credits"] = json!(view.credits);
        out["power"] = json!({
            "out": view.power_produced,
            "drain": view.power_drained,
            "low": view.low_power,
        });
        out["observer"] = json!(view.observer.is_some());
        let six_tabs = ctx.settings.effective_six_tabs();
        let tabs = if six_tabs && view.tabs.len() != 6 {
            let active_tab = presentation.sidebar().active_tab();
            let vehicle_disabled = view.tabs.get(3).is_none_or(|tab| tab.disabled);
            SidebarTab::all_six()
                .into_iter()
                .enumerate()
                .map(|(idx, tab)| {
                    let disabled = if idx < 3 {
                        view.tabs.get(idx).is_none_or(|t| t.disabled)
                    } else {
                        vehicle_disabled
                            || !items.iter().any(|item| {
                                item.get("tab").and_then(Value::as_u64) == Some(idx as u64)
                            })
                    };
                    json!({ "active": tab == active_tab, "disabled": disabled })
                })
                .collect()
        } else {
            view.tabs
                .iter()
                .map(|tab| json!({ "active": tab.active, "disabled": tab.disabled }))
                .collect()
        };
        out["tabs"] = Value::Array(tabs);
        out["compactOtherDrawers"] = json!(ctx.settings.effective_compact_non_build_drawers());
    }
    if let Some(alert) = attack_fraction(ctx.renderer, frontend.screen, match_view) {
        out["alert"] = json!(alert);
    }
    if let Some(radar) = radar_fraction(
        ctx.platform,
        ctx.renderer,
        frontend.screen,
        presentation,
        ctx.settings,
    ) {
        out["radar"] = json!(radar);
    }

    out["items"] = Value::Array(items);
    out["supers"] = Value::Array(supers);

    let selected = crate::app::input::dispatch::selected_in_order(
        match_view.input,
        match_view.sim_runtime,
        active_rules,
    );
    if let Some(runtime) = match_view.sim_runtime.runtime() {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        // Per type: its id, name, count, summed health ratio, whether it is
        // a building and whether it deploys.
        let mut groups: Vec<(String, String, usize, f32, bool, bool)> = Vec::new();
        for id in &selected {
            let Some((entity, core)) = sim.entities().get_with_core(*id) else {
                continue;
            };
            let type_name = sim.interner().resolve(entity.type_ref());
            let object = rules.object(type_name);
            let ratio = health_ratio(core.health(), object);
            if let Some(group) = groups
                .iter_mut()
                .find(|group| group.0.eq_ignore_ascii_case(type_name))
            {
                group.2 += 1;
                group.3 += ratio;
                continue;
            }
            let building = entity.category() == crate::map::entities::EntityCategory::Structure;
            let deploys = object.is_some_and(|object| {
                object.deploys_into.is_some() || object.deployer || object.undeploys_into.is_some()
            });
            groups.push((
                type_name.to_owned(),
                ui_name(object, type_name, csf),
                1,
                ratio,
                building,
                deploys,
            ));
        }
        out["selection"] = Value::Array(
            groups
                .into_iter()
                .map(|(id, name, count, ratio, building, deploys)| {
                    json!({
                        "id": id,
                        "name": name,
                        "count": count,
                        "hp": ratio / count as f32,
                        "building": building,
                        "deploy": deploys,
                    })
                })
                .collect(),
        );
        if let Some(id) = selected_building(frontend, match_view, ctx.shell_rules)
            && let Some(entity) = sim.entities().get(id)
        {
            let type_name = sim.interner().resolve(entity.type_ref());
            let object = rules.object(type_name);
            out["building"] = json!({
                "id": id,
                "name": ui_name(object, type_name, csf),
                // A unit factory: a construction yard has no primary or rally point.
                "factory": object.and_then(|object| object.factory_type()).is_some_and(
                    |factory| factory != crate::rules::object_type::FactoryType::BuildingType
                ),
            });
        }
        let owner =
            crate::app::input::commands::preferred_local_owner_name(match_view.sim_runtime)
                .and_then(|owner| sim.interner().get(&owner));
        let shown = hud(|hud| hud.info)
            .and_then(|id| Some((id, sim.entities().get_with_core(id)?)))
            .filter(|(_, (_, core))| core.health().current() > 0);
        match shown {
            Some((id, (entity, core))) => {
                let type_name = sim.interner().resolve(entity.type_ref());
                let object = rules.object(type_name);
                out["info"] = json!({
                    "id": id,
                    "type": type_name,
                    "name": ui_name(object, type_name, csf),
                    "hp": core.health().current().max(0),
                    "max": object.map_or(0, |object| object.strength),
                    "mine": owner == Some(entity.owner()),
                    "building": entity.category() == crate::map::entities::EntityCategory::Structure,
                    "cost": object.map(|object| object.cost),
                });
            }
            None => hud(|hud| hud.info = None),
        }
        let teams = sim.projected_control_groups();
        out["groups"] = Value::Array((1..=5).map(|n| json!(teams[n].len())).collect());
    }
    out
}

/// The type's name as the game shows it, or its id.
fn ui_name(
    object: Option<&crate::rules::object_type::ObjectType>,
    type_name: &str,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> String {
    object
        .map(|object| crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| type_name.to_owned())
}

/// Health over the type's Strength, 0 to 1.
fn health_ratio(
    health: crate::sim::combat::Health,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> f32 {
    let max = object.map_or(0, |object| object.strength);
    if max <= 0 {
        return 1.0;
    }
    (health.current() as f32 / max as f32).clamp(0.0, 1.0)
}

/// A touch drawer spans the full strips, including rows outside the desktop grid.
fn live_strip_items(
    match_state: &mut PresentationMatchMut<'_>,
) -> Vec<crate::ui::sidebar::SidebarItem> {
    let Some(owner_name) =
        crate::app::input::commands::preferred_local_owner_name(match_state.sim_runtime)
    else {
        return Default::default();
    };
    match_state
        .match_presentation
        .ensure_frame(match_state.sim_runtime);
    let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        match_state
            .match_presentation
            .frame(match_state.sim_runtime),
    ) else {
        return Default::default();
    };
    let Some(inputs) = frame.scene.ui.sidebar() else {
        return Default::default();
    };
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let owner = sim.interner().get(&owner_name).unwrap_or_default();
    let presentation = &match_state.match_presentation;
    let Some(view) = presentation.sidebar().projection().view() else {
        return Default::default();
    };
    let armed = match_state
        .input
        .targeting_mode()
        .map(|mode| match mode {
            crate::app::types::TargetingMode::BuildingPlacement(section) => {
                crate::ui::sidebar::ArmedSidebarEntry::BuildingPlacement(
                    section.type_id().to_string(),
                )
            }
            crate::app::types::TargetingMode::SuperWeapon(section) => {
                crate::ui::sidebar::ArmedSidebarEntry::SuperWeapon(section.clone())
            }
        });
    let strips = presentation.sidebar().projection().model.cameo_strips();
    let mut scratch = view.clone();
    scratch.items = SidebarTab::all()
        .into_iter()
        .flat_map(|tab| {
            crate::ui::sidebar::strip_items(
                tab,
                &inputs.queue_items,
                &inputs.build_options,
                &inputs.ready_buildings,
                armed.as_ref(),
                Some(sim.interner()),
                &inputs.sw_views,
                strips,
            )
        })
        .collect();
    let armed_building = armed
        .as_ref()
        .and_then(crate::ui::sidebar::ArmedSidebarEntry::as_building_placement)
        .and_then(|name| sim.interner().get(name));
    presentation
        .sidebar()
        .projection()
        .model
        .apply_cameo_draw_state(&mut scratch, sim, &frame, rules, owner, armed_building);
    scratch.items
}

fn strip_items(
    match_state: &mut PresentationMatchMut<'_>,
    settings: &RetailOptionsProfile,
) -> (Vec<Value>, Vec<Value>) {
    let list = live_strip_items(match_state);
    let Some(runtime) = match_state.sim_runtime.presentation() else {
        return Default::default();
    };
    let rules = &runtime.resources.rules;
    let six_tabs = settings.effective_six_tabs();
    let mut items = Vec::new();
    let mut supers = Vec::new();
    for item in &list {
        if item.is_superweapon {
            supers.push(json!({
                "section": item.super_weapon_section,
                "name": item.display_name,
                "ready": item.is_ready,
                "progress": item.progress,
                "online": !item.is_on_hold,
                "armed": item.is_armed,
            }));
            continue;
        }
        let category = item.queue_category;
        let Some(id) = crate::render::sidebar_cameo_atlas::touch_cameo_id(
            rules,
            category.object_category(),
            &item.type_id,
        ) else {
            continue;
        };
        let tab = SidebarTab::for_category_in_mode(category, six_tabs).tab_index();
        let repeating = match_state
            .input
            .build_repeat()
            .is_repeating(&item.type_id, item.queue_category);
        items.push(json!({
            "tab": tab,
            "id": id,
            "name": item.display_name,
            "cost": item.cost,
            "progress": item.progress,
            "ready": item.is_ready,
            "hold": item.is_on_hold,
            "building": item.is_building_this_type,
            "queued": item.queued_count,
            "enabled": item.enabled,
            "multiple": crate::app::input::build_repeat::repeats(category),
            "atLimit": item.at_build_limit,
            "endless": repeating,
        }));
    }
    (items, supers)
}
