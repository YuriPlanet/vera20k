//! The browser's touch HUD (experiment, `web::mobile_hud`): what the page's
//! overlay shows, and its buttons applied through the input owners the
//! sidebar, the command bar and the keys already use.
//!
//! While the page has it on (`set_touch_hud`) the match uses [`layout`]: the sidebar floats
//! on the left with only its radar, there is no command bar, and the
//! battlefield takes the whole screen. The overlay draws the money, power,
//! superweapons, build lists, selection, teams and orders itself.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::AppState;
use crate::app::input::hotkeys::HotkeyCommand;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::{SidebarAction, SidebarTab};

/// How often the overlay's state is published.
const PUBLISH_EVERY_MS: f64 = 150.0;

/// The built-in layout the overlay plays under (docs/interface-layout.md):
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
X=0
Y=0

[TouchHud.Field]
Parts=Messages,Timers,Banner,Powers
";

pub(crate) fn active() -> bool {
    crate::web::mobile_hud::active()
}

/// The match layout while the overlay is mounted, in place of the mod's and
/// the player's.
pub(crate) fn layout() -> Option<crate::ui::match_layout::MatchLayoutFile> {
    if !active() {
        return None;
    }
    let ini = crate::rules::ini_parser::IniFile::from_bytes(LAYOUT.as_bytes()).ok()?;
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
        shift: bool,
    },
    Super {
        section: String,
    },
    Order {
        order: String,
    },
    Combat,
    Group {
        n: usize,
        #[serde(default)]
        assign: bool,
    },
    SelectType {
        id: String,
    },
    Deselect,
    BoxSelect {
        on: bool,
    },
    Base,
    Event,
    Menu,
    Diplomacy,
    Chat,
    Repair,
    Sell,
    Scroll {
        up: bool,
    },
}

/// When the overlay last heard, and whether a match was on then.
#[derive(Default)]
struct Published {
    at_ms: f64,
    in_game: Option<bool>,
}

thread_local! {
    static PUBLISHED: std::cell::RefCell<Published> = std::cell::RefCell::default();
}

/// Apply the overlay's queued buttons and publish what it shows. Runs once
/// per pass of the app's frame service.
pub(crate) fn tick(state: &mut AppState) {
    if !active() {
        return;
    }
    let in_game = state.frontend.screen == GameScreen::InGame
        && state.match_state.sim_runtime.runtime().is_some();
    while let Some(line) = crate::web::mobile_hud::take_command() {
        if !in_game {
            continue;
        }
        match serde_json::from_str::<Command>(&line) {
            Ok(command) => apply(state, command),
            Err(error) => log::warn!("Touch HUD: bad command {line}: {error}"),
        }
    }
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as f64;
    let due = PUBLISHED.with(|published| {
        let mut published = published.borrow_mut();
        let due = published.in_game != Some(in_game) || now - published.at_ms >= PUBLISH_EVERY_MS;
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
        json!({ "v": crate::web::mobile_hud::PROTOCOL, "inGame": false })
    };
    crate::web::mobile_hud::publish(snapshot.to_string());
}

fn apply(state: &mut AppState, command: Command) {
    use crate::app::input::dispatch::{dispatch_command_bar, dispatch_hud_hotkey};
    match command {
        Command::Tab { tab } => {
            if let Some(tab) = SidebarTab::all().get(tab).copied() {
                sidebar(state, SidebarAction::SelectTab(tab));
            }
        }
        Command::Cameo { id, right, shift } => {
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
                    shift,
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
        Command::Order { order } => {
            let bar = match order.as_str() {
                "attackMove" => Some(5),
                "guard" => Some(6),
                "deploy" => Some(4),
                "stop" => Some(8),
                _ => None,
            };
            if let Some(bar) = bar {
                state.match_state.input.touch_force_fire = false;
                dispatch_command_bar(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    bar,
                    false,
                );
            } else if order == "scatter" {
                dispatch_hud_hotkey(state, HotkeyCommand::ScatterObject);
            } else if order == "forceFire" {
                let input = &mut state.match_state.input;
                input.touch_force_fire = !input.touch_force_fire;
                input.queued_order_mode = crate::app::types::OrderMode::Move;
            }
        }
        Command::Combat => dispatch_hud_hotkey(state, HotkeyCommand::CombatantSelect),
        Command::Group { n, assign } if n < 10 => dispatch_hud_hotkey(
            state,
            if assign {
                HotkeyCommand::TeamCreate(n)
            } else {
                HotkeyCommand::TeamSelect(n)
            },
        ),
        Command::Group { .. } => {}
        Command::SelectType { id } => select_type(state, &id),
        Command::Deselect => {
            crate::app::input::dispatch::unselect_all(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
            );
        }
        Command::BoxSelect { on } => state.match_state.input.touch_box_select = on,
        Command::Base => dispatch_hud_hotkey(state, HotkeyCommand::CenterBase),
        Command::Event => dispatch_hud_hotkey(state, HotkeyCommand::CenterOnRadarEvent),
        Command::Menu => dispatch_hud_hotkey(state, HotkeyCommand::Options),
        Command::Diplomacy => sidebar(state, SidebarAction::OpenDiplomacy),
        Command::Chat => {
            crate::app::input::chat::open_touch_edit(state);
        }
        Command::Repair => sidebar(state, SidebarAction::ToggleRepairMode),
        Command::Sell => sidebar(state, SidebarAction::ToggleSellMode),
        Command::Scroll { up } => dispatch_hud_hotkey(
            state,
            if up {
                HotkeyCommand::SidebarUp
            } else {
                HotkeyCommand::SidebarDown
            },
        ),
    }
}

fn sidebar(state: &mut AppState, action: SidebarAction) {
    crate::app::input::dispatch::apply_sidebar_action(
        &mut state.platform,
        &state.renderer,
        &state.diag,
        &mut state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &mut state.persistence,
        action,
    );
}

/// The strip a buildable type's cameo sits on.
fn cameo_tab(state: &AppState, id: &str) -> Option<SidebarTab> {
    let rules = crate::app::state::active_rules(&state.frontend, &state.match_state)?;
    let object = rules.object(id)?;
    Some(SidebarTab::for_category(
        crate::sim::production::category_for_object(object),
    ))
}

/// Keep only the selected objects of one type.
fn select_type(state: &mut AppState, type_name: &str) {
    let selected =
        crate::app::input::dispatch::selected_in_order(&state.frontend, &state.match_state);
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
    crate::app::input::dispatch::queue_selection_snapshot_command(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.persistence,
        keep,
        false,
    );
}

/// The radar's map picture as fractions of the frame (`x, y, w, h`), where a
/// one-finger drag stays the radar's own and the overlay leaves room.
pub(crate) fn radar_fraction(state: &AppState) -> Option<[f32; 4]> {
    let presentation = &state.match_state.match_presentation;
    let spec = &presentation.sidebar_layout_spec;
    let view = presentation.sidebar_projection.view()?;
    let frame = crate::app::state::sidebar_frame(
        &state.platform,
        &state.persistence,
        &state.renderer,
        &state.frontend.screen,
        spec,
    );
    let rect = frame.rect_to_frame(view.layout.minimap_rect(spec));
    let (w, h) = frame.frame_size();
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    Some([rect.x / w, rect.y / h, rect.w / w, rect.h / h])
}

/// Whether a finger landing at window pixel (`x`, `y`) pans the camera when
/// it drags: in a match, with the select box off, outside the radar.
pub(crate) fn one_finger_pans(state: &AppState, x: f64, y: f64) -> bool {
    if !active()
        || state.frontend.screen != GameScreen::InGame
        || state.match_state.input.touch_box_select
    {
        return false;
    }
    let size = state.platform.window.inner_size();
    let (fx, fy) = (
        (x / f64::from(size.width.max(1))) as f32,
        (y / f64::from(size.height.max(1))) as f32,
    );
    !radar_fraction(state)
        .is_some_and(|[rx, ry, rw, rh]| fx >= rx && fx < rx + rw && fy >= ry && fy < ry + rh)
}

fn snapshot(state: &mut AppState) -> Value {
    let (items, supers) = strip_items(state);
    let frontend = &state.frontend;
    let match_state = &state.match_state;
    let input = &match_state.input;
    let presentation = &match_state.match_presentation;
    let csf = state.process_assets.csf.as_ref();

    let mut out = json!({
        "v": crate::web::mobile_hud::PROTOCOL,
        "inGame": true,
        "boxSelect": input.touch_box_select,
        "attackMove": input.queued_order_mode == crate::app::types::OrderMode::AttackMove,
        "forceFire": input.touch_force_fire,
        "repair": presentation.sidebar_gadget_state.repair_mode_on,
        "sell": presentation.sidebar_gadget_state.sell_mode_on,
    });

    if let Some(view) = presentation.sidebar_projection.view() {
        out["credits"] = json!(view.credits);
        out["power"] = json!({
            "out": view.power_produced,
            "drain": view.power_drained,
            "low": view.low_power,
        });
        out["observer"] = json!(view.observer.is_some());
        out["tabs"] = Value::Array(
            view.tabs
                .iter()
                .map(|tab| json!({ "active": tab.active, "disabled": tab.disabled }))
                .collect(),
        );
    }
    if let Some(radar) = radar_fraction(state) {
        out["radar"] = json!(radar);
    }

    out["items"] = Value::Array(items);
    out["supers"] = Value::Array(supers);

    let selected = crate::app::input::dispatch::selected_in_order(frontend, match_state);
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let mut groups: Vec<(String, String, usize)> = Vec::new();
        for id in &selected {
            let Some(entity) = sim.entities().get(*id) else {
                continue;
            };
            let type_name = sim.interner().resolve(entity.type_ref());
            if let Some(group) = groups
                .iter_mut()
                .find(|(name, _, _)| name.eq_ignore_ascii_case(type_name))
            {
                group.2 += 1;
                continue;
            }
            let ui_name = rules
                .object(type_name)
                .map(|object| crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| type_name.to_owned());
            groups.push((type_name.to_owned(), ui_name, 1));
        }
        out["selection"] = Value::Array(
            groups
                .into_iter()
                .map(|(id, name, count)| json!({ "id": id, "name": name, "count": count }))
                .collect(),
        );
        let teams = sim.projected_control_groups();
        out["groups"] = Value::Array((1..=5).map(|n| json!(teams[n].len())).collect());
    }
    out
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
                "enabled": item.enabled,
            }));
            continue;
        }
        let tab = rules.object(&item.type_id).map_or(0, |object| {
            SidebarTab::for_category(crate::sim::production::category_for_object(object))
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
            "limit": item.at_build_limit,
            "armed": item.is_armed,
        }));
    }
    (items, supers)
}
