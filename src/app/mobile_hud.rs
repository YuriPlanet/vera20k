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

use crate::app::AppState;
use crate::app::input::hotkeys::HotkeyCommand;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::{SidebarAction, SidebarTab};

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
const DESIGN_W: f64 = 1280.0;
const DESIGN_H: f64 = 590.0;
const DESIGN_SCALE: (f64, f64) = (0.5, 1.25);
/// How wide the radar's frame is in the overlay's pixels.
const RADAR_DESIGN_W: f64 = 190.0;
/// The radar frame's width in the original sidebar's pixels.
const RADAR_SIDEBAR_W: f64 = 168.0;

/// The sidebar's size (frame pixels per 100 sidebar pixels) that draws the
/// radar as large as the overlay around it, on a frame `frame_width` wide:
/// the overlay's scale times its radar width, in the window's pixels, over
/// the frame's zoom. `None` while the HUD is off.
pub(crate) fn sidebar_percent(
    platform: &crate::app::PlatformState,
    frame_width: u32,
) -> Option<u32> {
    if !active() {
        return None;
    }
    let window = platform.window.inner_size();
    let dpr = platform.window.scale_factor().max(0.5);
    let (css_w, css_h) = (
        f64::from(window.width.max(1)) / dpr,
        f64::from(window.height.max(1)) / dpr,
    );
    let scale = (css_w / DESIGN_W)
        .min(css_h / DESIGN_H)
        .clamp(DESIGN_SCALE.0, DESIGN_SCALE.1);
    let window_px = RADAR_DESIGN_W * scale * dpr;
    let frame_px = window_px * f64::from(frame_width.max(1)) / f64::from(window.width.max(1));
    Some(((frame_px / RADAR_SIDEBAR_W * 100.0).round() as u32).max(50))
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
pub(crate) fn gestures(state: &AppState) -> bool {
    active()
        && state.frontend.screen == GameScreen::InGame
        && !state.match_state.match_presentation.in_game_menu.is_open()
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
    /// A choice of a card's quantity menu (`input::cameo_menu`): `action`
    /// is `1`, `5`, `10`, `endless`, `hold` or `cancel`.
    CameoMenu {
        id: String,
        action: String,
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
pub(crate) enum LeaveRequest {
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
pub(crate) fn take_leave_request() -> Option<LeaveRequest> {
    hud(|hud| hud.leave.take())
}

fn hud<T>(f: impl FnOnce(&mut Hud) -> T) -> T {
    HUD.with(|hud| f(&mut hud.borrow_mut()))
}

/// Drop any captured aimed-radar contact when in-game pointer state resets.
pub(crate) fn cancel_aim_radar_touch() {
    hud(|hud| hud.aim_radar_touch = None);
}

/// Apply the overlay's queued buttons and publish what it shows. Runs once
/// per pass of the app's frame service.
pub(crate) fn tick(state: &mut AppState) {
    if !active() {
        state.match_state.match_presentation.touch_hud_rects.clear();
        return;
    }
    let in_game = state.frontend.screen == GameScreen::InGame
        && state.match_state.sim_runtime.runtime().is_some();
    #[cfg(target_os = "android")]
    let replay = state.match_state.match_diagnostics.is_replay_playback();
    #[cfg(target_os = "android")]
    let watching = !replay && crate::app::match_runtime::watching::active(&state.match_state);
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
                apply(state, command);
            }
            #[cfg(target_os = "android")]
            Ok(_) if !gestures(state) => {}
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
            Ok(command) => apply(state, command),
            Err(error) => log::warn!("Touch HUD: bad command {line}: {error}"),
        }
    }
    if in_game {
        draw_pictures(state);
        if !cfg!(target_os = "android") || gestures(state) {
            poll_long_press(state);
        }
        keep_modes(state);
    } else {
        hud(|hud| *hud = Hud::default());
        state.match_state.match_presentation.touch_hud_rects.clear();
    }
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as f64;
    // Only Android's overlay moves its keys with `aimAt`; the browser page
    // keeps the usual rate.
    let publish_every =
        if cfg!(target_os = "android") && state.match_state.input.targeting_mode.is_some() {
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
        return;
    }
    let snapshot = if in_game {
        snapshot(state)
    } else {
        json!({ "v": crate::touch_hud::PROTOCOL, "inGame": false })
    };
    crate::touch_hud::publish(snapshot.to_string());
}

fn apply(state: &mut AppState, command: Command) {
    use crate::app::input::dispatch::{dispatch_command_bar, dispatch_hud_hotkey};
    match command {
        Command::Tab { tab } => {
            let selected = if state.settings.effective_six_tabs() {
                SidebarTab::all_six().get(tab).copied()
            } else {
                SidebarTab::all().get(tab).copied()
            };
            if let Some(tab) = selected {
                sidebar(state, SidebarAction::SelectTab(tab));
            }
        }
        Command::Cameo { id, right } => {
            let at_build_limit = state
                .match_state
                .match_presentation
                .sidebar_projection
                .view()
                .and_then(|view| view.items.iter().find(|item| item.type_id == id))
                .is_some_and(|item| item.at_build_limit);
            // The cameo's strip must be the one shown: the press reads it.
            if let Some(tab) = cameo_tab(state, &id) {
                sidebar(state, SidebarAction::SelectTab(tab));
            }
            sidebar(
                state,
                SidebarAction::CameoPress {
                    type_id: id,
                    right,
                    shift: false,
                    at_build_limit,
                },
            );
        }
        Command::Super { section } => sidebar(
            state,
            SidebarAction::SuperWeaponPress {
                section,
                right: false,
            },
        ),
        Command::Order { order, lock } => {
            let wanted = match order.as_str() {
                "attackMove" => Some(OrderLock::AttackMove),
                "forceFire" => Some(OrderLock::ForceFire),
                _ => None,
            };
            if let Some(mode) = wanted {
                let input = &mut state.match_state.input;
                let armed = match mode {
                    OrderLock::AttackMove => {
                        input.queued_order_mode == crate::app::types::OrderMode::AttackMove
                    }
                    OrderLock::ForceFire => input.touch_force_fire,
                };
                // A press on the armed button disarms it, locked or not.
                let disarm = !lock && (armed || hud(|hud| hud.lock == Some(mode)));
                hud(|hud| hud.lock = (lock && !disarm).then_some(mode));
                input.queued_order_mode = crate::app::types::OrderMode::Move;
                input.touch_force_fire = false;
                if !disarm {
                    match mode {
                        OrderLock::AttackMove => {
                            input.queued_order_mode = crate::app::types::OrderMode::AttackMove;
                        }
                        OrderLock::ForceFire => input.touch_force_fire = true,
                    }
                }
                return;
            }
            let bar = match order.as_str() {
                "attackMove" => Some(5),
                "guard" => Some(6),
                "deploy" => Some(4),
                "stop" => Some(8),
                _ => None,
            };
            if let Some(bar) = bar {
                state.match_state.input.touch_force_fire = false;
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                dispatch_command_bar(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    bar,
                    false,
                );
            } else if order == "scatter" {
                dispatch_hud_hotkey(state, HotkeyCommand::ScatterObject);
            } else if order == "follow" {
                dispatch_hud_hotkey(state, HotkeyCommand::Follow);
            } else if order == "formation" {
                dispatch_hud_hotkey(state, HotkeyCommand::FormationLine);
            }
        }
        Command::Combat { kind } => {
            dispatch_hud_hotkey(state, HotkeyCommand::CombatantSelect);
            if let Some(kind) = kind {
                keep_category(state, &kind);
            }
        }
        Command::Group { n, assign } if n < 10 => dispatch_hud_hotkey(
            state,
            if assign {
                HotkeyCommand::TeamCreate(n)
            } else {
                HotkeyCommand::TeamSelect(n)
            },
        ),
        Command::Group { .. } => {}
        Command::CameoMenu { id, action } => {
            use crate::app::input::cameo_menu::CameoMenuAction;
            let action = match action.as_str() {
                "1" => CameoMenuAction::Build(1),
                "5" => CameoMenuAction::Build(5),
                "10" => CameoMenuAction::Build(10),
                "endless" => CameoMenuAction::Endless,
                "hold" => CameoMenuAction::Hold,
                "cancel" => CameoMenuAction::Cancel,
                _ => return,
            };
            // The cameo's strip must be the one shown, and its view rebuilt
            // now: the press reads its build limit there.
            if let Some(tab) = cameo_tab(state, &id) {
                sidebar(state, SidebarAction::SelectTab(tab));
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::input::dispatch::sidebar::apply_cameo_menu(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &state.diag,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                &id,
                action,
            );
        }
        Command::SelectType { id } => select_type(state, &id),
        Command::Deselect => {
            hud(|hud| hud.lock = None);
            let input = &mut state.match_state.input;
            input.queued_order_mode = crate::app::types::OrderMode::Move;
            input.touch_force_fire = false;
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::input::dispatch::unselect_all(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
        }
        Command::Base => dispatch_hud_hotkey(state, HotkeyCommand::CenterBase),
        Command::Event => dispatch_hud_hotkey(state, HotkeyCommand::CenterOnRadarEvent),
        Command::Menu => {
            if state.match_state.match_diagnostics.is_replay_playback() {
                request_leave(LeaveRequest::Replay);
            } else if crate::app::match_runtime::watching::active(&state.match_state) {
                request_leave(LeaveRequest::Watching);
            } else {
                dispatch_hud_hotkey(state, HotkeyCommand::Options);
            }
        }
        Command::Chat { text } => crate::app::input::chat::send_line(state, &text),
        Command::Repair => sidebar(state, SidebarAction::ToggleRepairMode),
        Command::Sell => sidebar(state, SidebarAction::ToggleSellMode),
        Command::Confirm => {
            if state.match_state.input.targeting_mode.is_some() {
                click(state, winit::event::MouseButton::Left);
            }
        }
        Command::Drawer { open, x, y, w, h } => {
            state
                .match_state
                .match_presentation
                .touch_hud_rects
                .set_drawer(open, x, y, w, h);
        }
        Command::Dock { open, x, y, w, h } => {
            state
                .match_state
                .match_presentation
                .touch_hud_rects
                .set_dock(open, x, y, w, h);
        }
        Command::Safe { x, y, w, h } => {
            state
                .match_state
                .match_presentation
                .touch_hud_rects
                .set_safe(x, y, w, h);
        }
        Command::CancelAim => {
            if state.match_state.input.targeting_mode.is_some() {
                click(state, winit::event::MouseButton::Right);
            }
        }
        Command::CloseInfo => hud(|hud| hud.info = None),
        Command::SelectAllType { id } => {
            hud(|hud| hud.info = None);
            select_all_type(state, &id);
        }
        Command::SelectObject { id } => {
            hud(|hud| hud.info = None);
            select(state, vec![id]);
        }
        Command::Building { action } => building_order(state, &action),
        Command::Pan { dx, dy } if dx.is_finite() && dy.is_finite() => {
            let scale = state.platform.window.scale_factor() as f32;
            let input = &mut state.match_state.input;
            let zoom = input.zoom_level.max(0.01);
            let position = (
                input.camera_x + dx * scale / zoom,
                input.camera_y + dy * scale / zoom,
            );
            crate::app::input::camera::set_camera_position(input, position);
        }
        Command::Pan { .. } => {}
    }
}

fn sidebar(state: &mut AppState, action: SidebarAction) {
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    crate::app::input::dispatch::apply_sidebar_action(
        &mut state.platform,
        &state.config,
        &state.renderer,
        &state.diag,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.shell_layout,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.persistence,
        &mut state.settings,
        action,
    );
}

/// The strip a buildable type's cameo sits on.
fn cameo_tab(state: &AppState, id: &str) -> Option<SidebarTab> {
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    )?;
    let object = rules.object(id)?;
    Some(SidebarTab::for_category_in_mode(
        crate::sim::production::category_for_object(object),
        state.settings.effective_six_tabs(),
    ))
}

/// Keep only the selected objects of one type.
fn select_type(state: &mut AppState, type_name: &str) {
    let selected = crate::app::input::dispatch::selected_in_order(
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
    );
    let Some(sim) = state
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
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    crate::app::input::dispatch::queue_selection_snapshot_command(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.strings,
        &mut sounds,
        &state.settings,
        keep,
        false,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
}

/// Replace the selection with `ids`.
fn select(state: &mut AppState, ids: Vec<u64>) {
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    crate::app::input::dispatch::queue_selection_snapshot_command(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.strings,
        &mut sounds,
        &state.settings,
        ids,
        false,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
}

/// Keep only the selected objects of one kind: `infantry`, `vehicle` or
/// `aircraft`.
fn keep_category(state: &mut AppState, kind: &str) {
    use crate::map::entities::EntityCategory;
    let category = match kind {
        "infantry" => EntityCategory::Infantry,
        "vehicle" => EntityCategory::Unit,
        "aircraft" => EntityCategory::Aircraft,
        _ => return,
    };
    let selected = crate::app::input::dispatch::selected_in_order(
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
    );
    let Some(sim) = state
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
    select(state, keep);
}

/// Every own unit of `type_name` the player may select, across the map.
fn select_all_type(state: &mut AppState, type_name: &str) {
    let Some(runtime) = state.match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let control = sim.control_projection();
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    );
    let ids: Vec<u64> = sim
        .entities()
        .values_sorted()
        .filter(|entity| {
            sim.interner()
                .resolve(entity.type_ref())
                .eq_ignore_ascii_case(type_name)
                && control.can_select(entity.owner())
                && crate::app::input::entity_pick::is_local_player_selectable_object(
                    sim.interner(),
                    &control,
                    rules,
                    entity,
                )
        })
        .map(|entity| entity.stable_id())
        .collect();
    if !ids.is_empty() {
        select(state, ids);
    }
}

/// A press and release of `button` where the cursor is, as the mouse gives.
fn click(state: &mut AppState, button: winit::event::MouseButton) {
    use winit::event::ElementState;
    crate::app::input::dispatch::handle_mouse_input(state, button, ElementState::Pressed);
    crate::app::input::dispatch::handle_mouse_input(state, button, ElementState::Released);
}

/// The one selected object when it is an own building.
fn selected_building(state: &AppState) -> Option<u64> {
    let selected = crate::app::input::dispatch::selected_in_order(
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
    );
    let [id] = selected[..] else {
        return None;
    };
    let sim = &state.match_state.sim_runtime.runtime()?.simulation;
    let owner = crate::app::input::commands::preferred_local_owner_name(&state.match_state)?;
    let entity = sim.entities().get(id)?;
    (entity.category() == crate::map::entities::EntityCategory::Structure
        && sim.interner().get(&owner) == Some(entity.owner()))
    .then_some(id)
}

/// Repair, sell or make primary the selected own building, as its sidebar
/// mode's click or the primary click sends it.
fn building_order(state: &mut AppState, action: &str) {
    use crate::sim::command::Command as SimCommand;
    let Some(entity_id) = selected_building(state) else {
        return;
    };
    let payload = match action {
        "repair" => SimCommand::ToggleRepair { entity_id },
        "sell" => SimCommand::SellBuilding { entity_id },
        "primary" => SimCommand::TogglePrimaryFactory { entity_id },
        _ => return,
    };
    let Some(owner) =
        crate::app::input::commands::preferred_command_owner(&state.match_state.sim_runtime)
    else {
        return;
    };
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    crate::app::input::commands::schedule_command(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.strings,
        &mut sounds,
        &state.settings,
        &owner,
        payload,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
}

/// Each tick: a locked order mode is armed again after the order it gave, and
/// a building or a superweapon starts its aim at the middle of the screen.
fn keep_modes(state: &mut AppState) {
    let input = &mut state.match_state.input;
    match hud(|hud| hud.lock) {
        Some(OrderLock::AttackMove) => {
            input.queued_order_mode = crate::app::types::OrderMode::AttackMove;
        }
        Some(OrderLock::ForceFire) => input.touch_force_fire = true,
        None => {}
    }
    let aiming = input.targeting_mode.is_some();
    if aiming && !hud(|hud| hud.aiming) {
        let (x, y, w, h) = crate::app::input::camera::tactical_viewport_px(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation,
            &state.settings,
        );
        let input = &mut state.match_state.input;
        input.cursor_x = x as f32 + w as f32 / 2.0;
        input.cursor_y = y as f32 + h as f32 / 2.0;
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
pub(crate) fn aim_touch(
    state: &mut AppState,
    touch: &winit::event::Touch,
    mut output: crate::app::input::touch::TouchOutput,
) -> crate::app::input::touch::TouchOutput {
    if !gestures(state)
        || state.match_state.input.targeting_mode.is_none()
        || state.match_state.paused()
        || crate::app::input::campaign_input::is_locked(&state.match_state)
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
                && !state
                    .match_state
                    .input
                    .touch_mapper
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
                    state.match_state.input.cursor_x,
                    state.match_state.input.cursor_y,
                );
                state.match_state.input.set_cursor_from_window(
                    location,
                    state.renderer.tactical_zoom(&state.frontend.screen),
                    state.platform.confines_pointer(),
                );
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                let over = crate::app::presentation::sidebar_render::is_cursor_over_minimap(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.match_state,
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                    ),
                    &state.settings,
                );
                if over {
                    crate::app::input::radar::centre_view_at_cursor(
                        &state.platform,
                        &mut state.renderer,
                        &state.frontend,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                    );
                    let (vx, vy, vw, vh) = crate::app::input::camera::tactical_viewport_px(
                        &state.platform,
                        &state.renderer,
                        &state.frontend.screen,
                        &state.match_state.match_presentation,
                        &state.settings,
                    );
                    state.match_state.input.cursor_x = vx as f32 + vw as f32 / 2.0;
                    state.match_state.input.cursor_y = vy as f32 + vh as f32 / 2.0;
                    crate::app::match_runtime::sim_tick::update_building_placement_preview(
                        &state.platform,
                        &state.renderer,
                        &state.frontend,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                        crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                    );
                } else {
                    state.match_state.input.cursor_x = old.0;
                    state.match_state.input.cursor_y = old.1;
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
        && state.match_state.input.touch_mapper.tracks_finger(touch_id)
        && state.match_state.input.touch_mapper.tracked_count() == 1;
    if !lone_tracked {
        drop_aim_clicks(&mut output);
        return output;
    }
    let old_cursor = (
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
    );
    state.match_state.input.set_cursor_from_window(
        location,
        state.renderer.tactical_zoom(&state.frontend.screen),
        state.platform.confines_pointer(),
    );
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let over_gadget = crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        &state.settings,
    );
    let over_minimap = over_gadget
        && crate::app::presentation::sidebar_render::is_cursor_over_minimap(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                &state.match_state.sim_runtime,
            ),
            &state.settings,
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
                crate::app::input::radar::centre_view_at_cursor(
                    &state.platform,
                    &mut state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                let (vx, vy, vw, vh) = crate::app::input::camera::tactical_viewport_px(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &state.match_state.match_presentation,
                    &state.settings,
                );
                state.match_state.input.cursor_x = vx as f32 + vw as f32 / 2.0;
                state.match_state.input.cursor_y = vy as f32 + vh as f32 / 2.0;
                crate::app::match_runtime::sim_tick::update_building_placement_preview(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                );
            } else {
                // Starting on the black border or an offline radar captures
                // the contact without moving the camera or pending target.
                state.match_state.input.cursor_x = old_cursor.0;
                state.match_state.input.cursor_y = old_cursor.1;
            }
        } else {
            // A battlefield drag that merely crosses the radar must not jump
            // the camera or move the preview onto the radar.
            state.match_state.input.cursor_x = old_cursor.0;
            state.match_state.input.cursor_y = old_cursor.1;
        }
        swallow(&mut output);
        return output;
    }
    // Off the radar, leave cursor movement to `output`'s own `CursorMoved`
    // and hold back clicks for the overlay's Confirm button.
    state.match_state.input.cursor_x = old_cursor.0;
    state.match_state.input.cursor_y = old_cursor.1;
    drop_aim_clicks(&mut output);
    output
}

fn swallow(output: &mut crate::app::input::touch::TouchOutput) {
    for event in &mut output.events {
        *event = None;
    }
    output.tapped = false;
    output.held = false;
    output.pan = None;
    #[cfg(target_os = "android")]
    {
        output.pinch = None;
    }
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
fn object_under_cursor(state: &AppState) -> Option<u64> {
    crate::app::input::entity_pick::cursor_hover_object(
        &state.config,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
    )?
    .techno()
    .map(|target| target.stable_id)
}

/// Draw the cameos the overlay asked for.
fn draw_pictures(state: &AppState) {
    let wanted = crate::touch_hud::take_wanted_pictures();
    if wanted.is_empty() {
        return;
    }
    let (Some(assets), Some(runtime)) = (
        state.process_assets.manager(),
        state.match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let palette = crate::app::loading::init_helpers::load_sidebar_cameo_palette(assets);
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
/// frame service: the same answer as a held touch (`handler`), with the select
/// box's press given straight to the mouse input.
fn poll_long_press(state: &mut AppState) {
    if state.match_state.input.targeting_mode.is_some()
        || hud(|hud| hud.aim_radar_touch.is_some())
    {
        return;
    }
    let now = crate::util::time::Instant::now();
    let Some(origin) = state.match_state.input.touch_mapper.poll_held(now) else {
        return;
    };
    crate::app::state::set_cursor_from_window(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state.input,
        origin.x as f32,
        origin.y as f32,
    );
    if long_press(state) {
        state.match_state.input.touch_mapper.end_held();
        return;
    }
    // The mapper's own events would only move the cursor there and press.
    let _ = state
        .match_state
        .input
        .touch_mapper
        .begin_held_box(winit::event::DeviceId::dummy());
    crate::app::input::dispatch::handle_mouse_input(
        state,
        winit::event::MouseButton::Left,
        winit::event::ElementState::Pressed,
    );
}

/// A long press: the object under it gets an info card (true); on empty
/// ground the caller draws the select box (false). Aiming, it does nothing.
pub(crate) fn long_press(state: &mut AppState) -> bool {
    if crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        &state.settings,
    ) {
        return true;
    }
    if state.match_state.input.targeting_mode.is_some() {
        return true;
    }
    match object_under_cursor(state) {
        Some(id) => {
            hud(|hud| hud.info = Some(id));
            true
        }
        None => false,
    }
}

/// A tap that clicked: a second one on the same own unit type soon after
/// selects every one of them on the screen.
pub(crate) fn tapped(state: &mut AppState) {
    if crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        ),
        &state.settings,
    ) {
        return;
    }
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as f64;
    let own_type = object_under_cursor(state).and_then(|id| {
        let sim = &state.match_state.sim_runtime.runtime()?.simulation;
        let owner = crate::app::input::commands::preferred_local_owner_name(&state.match_state)?;
        let entity = sim.entities().get(id)?;
        (entity.category() != crate::map::entities::EntityCategory::Structure
            && sim.interner().get(&owner) == Some(entity.owner()))
        .then(|| sim.interner().resolve(entity.type_ref()).to_owned())
    });
    let double = hud(|hud| {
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
    });
    if double {
        crate::app::input::dispatch::dispatch_hud_type_select(state);
    }
}

/// Where the newest attack on the player's base or harvesters is, as
/// fractions of the frame (off the screen when below 0 or above 1).
fn attack_fraction(state: &AppState) -> Option<[f32; 2]> {
    let match_state = &state.match_state;
    let (rx, ry) = match_state
        .match_presentation
        .minimap
        .as_ref()?
        .newest_attack_cell()?;
    let z = match_state
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level);
    let (wx, wy) = crate::app::input::camera::cell_centre_world_point(rx, ry, z);
    let input = &match_state.input;
    let (w, h) = state.renderer.render_size(&state.frontend.screen);
    Some([
        (wx - input.camera_x) * input.zoom_level / w.max(1) as f32,
        (wy - input.camera_y) * input.zoom_level / h.max(1) as f32,
    ])
}

/// The radar's map picture as fractions of the frame (`x, y, w, h`), where a
/// one-finger drag stays the radar's own and the overlay leaves room.
pub(crate) fn radar_fraction(state: &AppState) -> Option<[f32; 4]> {
    let presentation = &state.match_state.match_presentation;
    let spec = &presentation.sidebar_layout_spec;
    let frame = crate::app::state::sidebar_frame(
        &state.platform,
        &state.settings,
        &state.renderer,
        &state.frontend.screen,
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
    match_state: &crate::app::match_runtime::state::MatchState,
    frame: crate::ui::sidebar::SidebarFrame,
) -> Option<crate::ui::sidebar::Rect> {
    if !active() {
        return None;
    }
    match_state.match_presentation.radar_aperture(frame)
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
        input.targeting_mode.as_ref()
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
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> Option<Value> {
    let input = &match_state.input;
    let presentation = &match_state.match_presentation;
    let frame_scale = renderer.frame_scale(screen);
    let rect = if let Some(id) = super_weapon_aim_cursor_id(input, rules) {
        // The superweapon targeting icon is the software cursor itself.
        let cursor = presentation.software_cursor.as_ref()?;
        let sequence = cursor.get(id)?;
        let frame = sequence.frames.first()?;
        crate::app::presentation::placement_geometry::cursor_window_rect(
            (input.cursor_x, input.cursor_y),
            sequence.hotspot,
            (frame.width, frame.height),
            frame_scale,
        )
    } else {
        let preview = input.building_placement_preview.as_ref()?;
        let type_id = input.armed_building_type()?;
        let rules = rules?;
        let assets = process_assets.manager()?;
        let key = (
            type_id.to_owned(),
            presentation.theater_name.clone(),
            presentation.theater_ext.clone(),
        );
        let bounds = hud(|hud| {
            if let Some(bounds) = hud.placement_bounds.get(&key) {
                return *bounds;
            }
            let bounds = crate::app::presentation::placement_geometry::building_bounds(
                assets,
                rules,
                type_id,
                &presentation.theater_name,
                &presentation.theater_ext,
            );
            hud.placement_bounds.insert(key, bounds);
            bounds
        })?;
        crate::app::presentation::placement_geometry::window_rect(
            preview,
            bounds,
            (input.camera_x, input.camera_y),
            input.zoom_level,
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
        presentation,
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

fn snapshot(state: &mut AppState) -> Value {
    let (mut items, supers) = strip_items(state);
    let frontend = &state.frontend;
    let match_state = &state.match_state;
    let input = &match_state.input;
    let presentation = &match_state.match_presentation;
    let csf = state.strings.table();
    let side = crate::app::presentation::sidebar_render::touch_hud_side(
        match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(frontend.shell_route, &frontend.screen),
            &state.shell_rules,
            &match_state.sim_runtime,
        ),
    );

    let aim = input.targeting_mode.as_ref().map(|mode| match mode {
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
        "menu": presentation.in_game_menu.is_open(),
        "aim": aim,
        "orderLock": lock,
        "attackMove": input.queued_order_mode == crate::app::types::OrderMode::AttackMove,
        "forceFire": input.touch_force_fire,
        "repair": presentation.sidebar_gadget_state.repair_mode_on,
        "sell": presentation.sidebar_gadget_state.sell_mode_on,
    });
    #[cfg(target_os = "android")]
    {
        if let Some(aim_at) = aim_at(
            &state.platform,
            &state.renderer,
            &frontend.screen,
            match_state,
            &state.process_assets,
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(frontend.shell_route, &frontend.screen),
                &state.shell_rules,
                &state.match_state.sim_runtime,
            ),
            &state.settings,
            state.config.high_terrain_building_lift(),
        ) {
            out["aimAt"] = aim_at;
        }
        out["replay"] = json!(match_state.match_diagnostics.is_replay_playback());
        out["watching"] = json!(crate::app::match_runtime::watching::active(match_state));
    }

    if let Some(view) = presentation.sidebar_projection.view() {
        out["credits"] = json!(view.credits);
        out["power"] = json!({
            "out": view.power_produced,
            "drain": view.power_drained,
            "low": view.low_power,
        });
        out["observer"] = json!(view.observer.is_some());
        let six_tabs = state.settings.effective_six_tabs();
        let tabs = if six_tabs && view.tabs.len() != 6 {
            let active_tab = presentation.active_sidebar_tab;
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
    }
    if let Some(alert) = attack_fraction(state) {
        out["alert"] = json!(alert);
    }
    if let Some(radar) = radar_fraction(state) {
        out["radar"] = json!(radar);
    }

    // A card's quantity menu: whether it builds endlessly, and whether it
    // may build more than one at a time (`input::cameo_menu`).
    for item in &mut items {
        let Some(id) = item["id"].as_str().map(str::to_owned) else {
            continue;
        };
        item["endless"] = json!(match_state.input.build_repeat.is_repeating(&id));
        item["many"] = json!(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(frontend.shell_route, &frontend.screen),
                &state.shell_rules,
                &match_state.sim_runtime,
            )
            .and_then(|rules| rules.object(&id))
            .map(crate::sim::production::category_for_object)
            .is_some_and(|category| crate::app::input::cameo_menu::offers(
                category,
                crate::app::input::cameo_menu::CameoMenuAction::Endless,
                state.settings.shift_queue(),
            ))
        );
    }
    out["items"] = Value::Array(items);
    out["supers"] = Value::Array(supers);

    let selected = crate::app::input::dispatch::selected_in_order(
        match_state,
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(frontend.shell_route, &frontend.screen),
            &state.shell_rules,
            &match_state.sim_runtime,
        ),
    );
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        // Per type: its id, name, count, summed health ratio, whether it is
        // a building and whether it deploys.
        let mut groups: Vec<(String, String, usize, f32, bool, bool)> = Vec::new();
        for id in &selected {
            let Some(entity) = sim.entities().get(*id) else {
                continue;
            };
            let type_name = sim.interner().resolve(entity.type_ref());
            let object = rules.object(type_name);
            let ratio = health_ratio(entity, object);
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
        if let Some(id) = selected_building(state)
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
        let owner = crate::app::input::commands::preferred_local_owner_name(match_state)
            .and_then(|owner| sim.interner().get(&owner));
        let shown = hud(|hud| hud.info)
            .and_then(|id| Some((id, sim.entities().get(id)?)))
            .filter(|(_, entity)| entity.health.current() > 0);
        match shown {
            Some((id, entity)) => {
                let type_name = sim.interner().resolve(entity.type_ref());
                let object = rules.object(type_name);
                out["info"] = json!({
                    "id": id,
                    "type": type_name,
                    "name": ui_name(object, type_name, csf),
                    "hp": entity.health.current().max(0),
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
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
) -> f32 {
    let max = object.map_or(0, |object| object.strength);
    if max <= 0 {
        return 1.0;
    }
    (entity.health.current() as f32 / max as f32).clamp(0.0, 1.0)
}

/// Every strip's whole order, each cameo with its live drawn state, and the
/// superweapons apart.
fn strip_items(state: &mut AppState) -> (Vec<Value>, Vec<Value>) {
    let match_state = &mut state.match_state;
    let Some(owner_name) = crate::app::input::commands::preferred_local_owner_name(match_state)
    else {
        return Default::default();
    };
    match_state.sim_runtime.ensure_frame();
    let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        match_state.sim_runtime.frame(),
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
    let Some(view) = presentation.sidebar_projection.view() else {
        return Default::default();
    };
    let armed = match_state
        .input
        .targeting_mode
        .as_ref()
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
    let strips = presentation.sidebar_projection.model.cameo_strips();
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
        .sidebar_projection
        .model
        .apply_cameo_draw_state(&mut scratch, sim, frame, rules, owner, armed_building);
    let six_tabs = state.settings.effective_six_tabs();
    let mut items = Vec::new();
    let mut supers = Vec::new();
    for item in &scratch.items {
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
        let tab = rules.object(&item.type_id).map_or(0, |object| {
            SidebarTab::for_category_in_mode(
                crate::sim::production::category_for_object(object),
                six_tabs,
            )
            .tab_index()
        });
        items.push(json!({
            "tab": tab,
            "id": item.type_id,
            "name": item.display_name,
            "cost": item.cost,
            "progress": item.progress,
            "ready": item.is_ready,
            "hold": item.is_on_hold,
            "building": item.is_building_this_type,
            "queued": item.queued_count,
            "enabled": item.enabled,
        }));
    }
    (items, supers)
}
