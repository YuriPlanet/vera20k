//! Project the same options table as the in-game menu. Each control validates
//! its wire value against its own offered choices before calling a profile setter.
use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Display, RetailOptionsProfile as Profile};
use crate::app::persistence::options::{
    audio::AudioVolume, launcher::launcher_values_from_profile,
};
use crate::i18n::tr;
use crate::ui::main_menu_dialogs::options::{
    self as ui, LauncherCheckboxId as Check, LauncherComboId as List, LauncherTrackbarId as Slider,
    Setting, SidebarSize, Zoom,
};
use crate::ui::shell::game_speed::SpeedContext;

pub(super) struct Devices {
    pub screens: Vec<Value>,
    pub(super) monitors: Vec<(String, String)>,
    pub(super) outputs: Vec<(String, String)>,
    pub(super) copilots: Vec<String>,
    pub(super) other_automation: bool,
    pub(super) max_zoom: Vec<Zoom>,
}

impl Devices {
    pub fn new(
        displays: &[Display],
        width: u32,
        height: u32,
        copilots_dirs: &[std::path::PathBuf],
    ) -> Self {
        let mut monitors = vec![(String::new(), tr("VERA:GraphicsApiAuto"))];
        let mut screens = Vec::new();
        let mut max_zoom = Vec::new();
        // Windowed startup uses logical pixels. Full screen uses the monitor's
        // physical dimensions. Include both so changing screens needs no I/O.
        let windows = displays.iter().flat_map(|d| {
            let scaled = |n: u32| (f64::from(n) * d.scale.unwrap_or(1.0)).round() as u32;
            [
                (Some(&d.id), true, d.width, d.height),
                (Some(&d.id), false, scaled(width), scaled(height)),
            ]
        });
        for (id, fullscreen, w, h) in std::iter::once((None, false, width, height)).chain(windows) {
            if let Some(name) = id.filter(|_| fullscreen) {
                monitors.push((name.clone(), format!("{name} · {w} × {h}")));
            }
            let zooms = Zoom::choices(w, h);
            if zooms.len() > max_zoom.len() {
                max_zoom = zooms.clone();
            }
            let sizes: Vec<_> = zooms.into_iter().map(|zoom| {
                let frame = ui::ZoomGeometry::new(w,h,zoom.percent(w,h),ui::FrameShape::Window);
                let sidebar: Vec<_> = SidebarSize::choices(frame.src_width,frame.src_height)
                    .iter().map(|s|s.ini_value().to_string()).collect();
                json!({"value":zoom.ini_value().to_string(),"label":ui::zoom_label(zoom,(w,h),false),
                    "original":ui::zoom_label(zoom,(w,h),true),"sidebar":sidebar})
            }).collect();
            screens
                .push(json!({"id":id,"fullscreen":fullscreen,"width":w,"height":h,"zooms":sizes}));
        }
        let mut outputs = vec![(String::new(), tr("VERA:AudioOutputSystemDefault"))];
        outputs.extend(
            crate::audio::output_health::list_outputs()
                .0
                .into_iter()
                .filter(|o| !o.id.contains(['\r', '\n', '\0']))
                .map(|o| (o.id, o.name)),
        );
        let copilots = crate::bot_files::list_wasm_files_in_dirs(copilots_dirs);
        Self {
            screens,
            monitors,
            outputs,
            copilots,
            other_automation: crate::app::input::hotkeys::offline_controller_configured()
                || crate::map::source::mod_dir().is_some_and(crate::app::mods::has_client_module),
            max_zoom,
        }
    }
}

fn toggle(value: &mut bool, change: Option<&Value>) -> Result<Value> {
    if let Some(v) = change {
        *value = v.as_bool().context("Expected a switch")?;
    }
    Ok(json!({"kind":"toggle","value":*value}))
}

fn select<T>(
    current: T,
    choices: impl IntoIterator<Item = T>,
    change: Option<&Value>,
    key: impl Fn(&T) -> String,
    label: impl Fn(&T) -> String,
    set: impl FnOnce(T),
) -> Result<Value> {
    let mut value = key(&current);
    let mut options = vec![];
    let mut selected = None;
    for choice in choices {
        let id = key(&choice);
        options.push(json!({"value":id,"label":label(&choice)}));
        if change.and_then(Value::as_str) == Some(&id) {
            value = id;
            selected = Some(choice);
        }
    }
    if change.is_some() {
        set(selected.context("Choice is unavailable")?);
    }
    Ok(json!({"kind":"select","value":value,"choices":options}))
}

fn list(id: List, p: &mut Profile, change: Option<&Value>, devices: &Devices) -> Result<Value> {
    macro_rules! field {
        ($current:expr, $items:expr, $label:expr, $setter:ident) => {
            select(
                $current,
                $items,
                change,
                |v| v.ini_value().to_string(),
                |v| ($label)(*v),
                |v| p.$setter(v),
            )
        };
    }
    match id {
        // Switching profiles is an action on the game's Options page, outside ROWS.
        List::Profile => bail!("Play Profiles must be switched in the game"),
        List::Zoom => field!(
            p.zoom(),
            devices.max_zoom.clone(),
            |z: Zoom| match z {
                Zoom::Auto => tr("VERA:GraphicsApiAuto"),
                Zoom::Percent(percent) => format!("{percent}%"),
            },
            choose_zoom
        ),
        List::Sidebar => field!(
            p.sidebar(),
            SidebarSize::choices(1280, 960),
            SidebarSize::label,
            choose_sidebar
        ),
        List::SidebarColumns => field!(
            p.sidebar_columns(),
            ui::SidebarColumns::choices(),
            ui::SidebarColumns::label,
            choose_sidebar_columns
        ),
        List::HealthBars => field!(
            p.health_bars(),
            ui::HealthBarMode::choices(),
            ui::HealthBarMode::label,
            choose_health_bars
        ),
        List::ColorVision => field!(
            p.color_vision(),
            ui::ColorVisionMode::choices(),
            ui::ColorVisionMode::label,
            choose_color_vision
        ),
        List::GraphicsApi => field!(
            p.graphics_api(),
            ui::GraphicsApi::choices(),
            ui::GraphicsApi::label,
            choose_graphics_api
        ),
        List::Font => field!(
            p.font(),
            ui::ClientFont::CHOICES,
            |v: ui::ClientFont| tr(v.label()),
            choose_font
        ),
        List::LeftSupportPowerLayout => field!(
            p.left_support_power_layout(),
            ui::LeftSupportPowerLayout::CHOICES,
            ui::LeftSupportPowerLayout::label,
            choose_left_support_power_layout
        ),
        List::LeftSupportPowerScale => field!(
            p.left_support_power_scale(),
            ui::LeftSupportPowerScale::CHOICES,
            ui::LeftSupportPowerScale::label,
            choose_left_support_power_scale
        ),
        List::ChatBoxTopLeft => field!(
            p.chat_box_top_left(),
            ui::ChatBoxTopLeft::CHOICES,
            ui::ChatBoxTopLeft::label,
            choose_chat_box_top_left
        ),
        List::Ares => field!(p.ares(), ui::ares_choices(), ui::ares_label, choose_ares),
        List::Kratos => field!(
            p.kratos(),
            ui::kratos_choices(),
            ui::kratos_label,
            choose_kratos
        ),
        List::Npatch => field!(
            p.npatch(),
            ui::npatch_choices(),
            ui::npatch_label,
            choose_npatch
        ),
        List::Phobos => field!(
            p.phobos(),
            ui::phobos_choices(),
            ui::phobos_label,
            choose_phobos
        ),
        List::HdLook => {
            let available = crate::render::hd_art::pack_available();
            ensure!(available || change.is_none(), "HD art pack unavailable");
            let mut field = select(
                // As in the game's own list: Off without a pack.
                ui::HdLook::from_on(p.hd_art_on() && available),
                ui::HdLook::choices(),
                change,
                |v| v.is_on().to_string(),
                |v| v.label(),
                |v| p.show_hd_art(v.is_on()),
            )?;
            field["disabled"] = json!(!available);
            Ok(field)
        }
        List::Display => select(
            (p.display().ini_value().to_owned(), String::new()),
            devices.monitors.clone(),
            change,
            |v| v.0.clone(),
            |v| v.1.clone(),
            |v| p.choose_display(ui::DisplayTarget::from_ini_value(&v.0)),
        ),
        List::AudioOutput => select(
            (p.audio_output().to_owned(), String::new()),
            devices.outputs.clone(),
            change,
            |v| v.0.clone(),
            |v| v.1.clone(),
            |v| p.choose_audio_output(v.0),
        ),
        List::Language => {
            // An empty preference follows the system, independently of --lang
            // which controls the language of the editor's captions.
            let current = p.language().unwrap_or_default().to_owned();
            select(
                (current, String::new()),
                std::iter::once((String::new(), tr("VERA:GraphicsApiAuto")))
                    .chain(crate::i18n::choices().into_iter().map(|l| (l.tag, l.name))),
                change,
                |v| v.0.clone(),
                |v| v.1.clone(),
                |v| p.choose_language(v.0),
            )
        }
        List::Copilot => {
            let saved = p.copilot();
            let current = devices
                .copilots
                .iter()
                .find(|file| file.eq_ignore_ascii_case(saved))
                .cloned()
                .unwrap_or_default();
            let all_files = &devices.copilots;
            let options = std::iter::once((String::new(), tr("VERA:CopilotOff"))).chain(
                all_files.iter().map(|f| {
                    (
                        f.clone(),
                        crate::bot_files::copilot_display_label(f, all_files),
                    )
                }),
            );
            let missing = change.is_none() && !saved.is_empty() && current.is_empty();
            let mut field = select(
                (current, String::new()),
                options,
                change,
                |v| v.0.clone(),
                |v| v.1.clone(),
                |v| p.choose_copilot(v.0),
            )?;
            // An explicit Off must be selectable even when the saved file
            // is missing. Older launchers still display the safe Off value.
            if missing {
                field["missingSelection"] = json!(true);
            }
            Ok(field)
        }
    }
}

/// Launch requests carry speed codes. The Game Options slider carries a
/// position, with Unlimited and 90 in a different order from network play.
pub(super) fn match_defaults(profile: &Profile) -> Value {
    let difficulty = ui::admitted_initial_position(i64::from(profile.difficulty()), 2);
    let speed = crate::sim::game_options::clamp_game_speed(profile.game_speed());
    json!({
        "gameSpeed":speed, "difficulty":difficulty,
        "offlineCheats":profile.skirmish_cheats()
    })
}

fn slider(id: Slider, p: &mut Profile, pos: u8, change: Option<&Value>) -> Result<Value> {
    use Slider::*;
    let (min, max, step, value, unit) = match id {
        Score | Sound | Voice => (0, 100, 10, i32::from(pos) * 10, "%"),
        HouseColorStrength => (
            1,
            i32::from(crate::rules::house_colors::STRENGTH_MAX),
            1,
            i32::from(p.house_color_strength()),
            "",
        ),
        WheelZoomStep => (
            i32::from(ui::WHEEL_ZOOM_STEP_MIN),
            i32::from(ui::WHEEL_ZOOM_STEP_MAX),
            1,
            i32::from(p.wheel_zoom_step()),
            "%",
        ),
        WheelZoomSmoothness => (
            i32::from(ui::WHEEL_ZOOM_SMOOTHNESS_MIN),
            i32::from(ui::WHEEL_ZOOM_SMOOTHNESS_MAX),
            1,
            i32::from(p.wheel_zoom_smoothness()),
            "",
        ),
        EvaNotificationCompensation => (
            i32::from(ui::EVA_NOTIFICATION_COMPENSATION_MIN),
            i32::from(ui::EVA_NOTIFICATION_COMPENSATION_MAX),
            1,
            i32::from(p.eva_notification_compensation()),
            "",
        ),
        Detail => (0, 1, 1, i32::from(pos), ""),
        Scroll => (0, 6, 1, i32::from(pos), ""),
        GameSpeed => (
            0,
            crate::ui::shell::game_speed::MAX_POSITION,
            1,
            SpeedContext::Offline.visual_position(i32::from(
                crate::sim::game_options::clamp_game_speed(p.game_speed()),
            )),
            "",
        ),
        SidebarColumns => bail!("Sidebar columns use the shared list"),
    };
    let value = if let Some(v) = change {
        let n = v
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .context("Expected an integer")?;
        ensure!(
            (min..=max).contains(&n) && (n - min) % step == 0,
            "Invalid slider position"
        );
        match id {
            Score | Sound | Voice => {
                let channel = match id {
                    Score => AudioVolume::Score,
                    Sound => AudioVolume::Sound,
                    _ => AudioVolume::Voice,
                };
                p.store_volume(channel, n as f32 / 100.);
            }
            HouseColorStrength => p.choose_house_color_strength(n as u8),
            WheelZoomStep => p.choose_wheel_zoom_step(n as u8),
            WheelZoomSmoothness => p.choose_wheel_zoom_smoothness(n as u8),
            EvaNotificationCompensation => p.choose_eva_notification_compensation(n as u8),
            Detail => {
                p.choose_detail_level(n * 2);
            }
            Scroll => p.choose_scroll_rate(6 - n),
            GameSpeed => p.choose_game_speed(SpeedContext::Offline.stored_speed(n)),
            SidebarColumns => unreachable!(),
        }
        n
    } else {
        value
    };
    let names: &[&str] = match id {
        Detail => &["Low", "High"],
        Scroll => &[
            "Slowest", "Slower", "Slow", "Medium", "Fast", "Faster", "Fastest",
        ],
        GameSpeed => &[
            "Slowest",
            "Slower",
            "Slow",
            "Medium",
            "Fast",
            "Faster",
            "90/s",
            "Unlimited",
        ],
        EvaNotificationCompensation => &["Off", "Low", "Medium", "High"],
        _ => &[],
    };
    Ok(
        json!({"kind":"range","value":value,"min":min,"max":max,"step":step,"unit":unit,"names":names}),
    )
}

pub(super) fn edit(
    before: &Profile,
    changes: &BTreeMap<String, Value>,
    devices: &Devices,
) -> Result<(Profile, Vec<Value>)> {
    let mut p = before.clone();
    // Older desktop clients can still submit a campaign preference. The
    // launcher reads it through match defaults, outside the settings rows.
    const LEGACY_DIFFICULTY: &str = "Difficulty";
    if let Some(value) = changes.get(LEGACY_DIFFICULTY) {
        let level = value
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .filter(|level| (0..=crate::ui::campaign_shell::DIFFICULTY_MAX).contains(level))
            .context("Invalid campaign difficulty")?;
        p.choose_difficulty(level);
    }
    let values = launcher_values_from_profile(&p);
    let labels = ui::LauncherOptionsLabels::resolve(&|_| None);
    let mut rows = vec![];
    for row in ui::ROWS.iter().filter(|row| row.setting.available()) {
        let change = changes.get(row.id);
        if devices.copilots.is_empty() {
            match row.setting {
                Setting::List(List::Copilot) => continue,
                Setting::Checkbox(Check::AutomationAllowed)
                    if !devices.other_automation && !before.automation_allowed() => continue,
                _ => {}
            }
        }
        let mut field = match row.setting {
            Setting::List(id) => list(id, &mut p, change, devices)?,
            Setting::Slider(id) => slider(id, &mut p, values[id], change)?,
            Setting::Checkbox(Check::PerformanceStats) => {
                ensure!(change.is_none(), "FPS counter is a live action");
                json!({"kind":"live","value":null})
            }
            Setting::Checkbox(id) => {
                let mut value = if id == Check::FullScreen {
                    p.full_screen()
                } else {
                    p.box_ticked(id)
                };
                let field = toggle(&mut value, change)?;
                if change.is_some() {
                    if id == Check::FullScreen {
                        p.follow_full_screen(value);
                    } else {
                        p.tick_box(id, value);
                    }
                }
                field
            }
        };
        let label = if row.id == "GameSpeed" {
            "Default game speed".to_owned()
        } else {
            crate::i18n::label(None, row.caption, labels.get(row.caption))
        };
        field["id"] = json!(row.id);
        field["page"] = json!(format!("{:?}", row.page));
        field["label"] = json!(label);
        field["help"] = json!(crate::i18n::label(None, row.help, ""));
        rows.push(field);
    }
    let mut music = p.in_game_music();
    let mut field = toggle(&mut music, changes.get("InGameMusic"))?;
    p.choose_in_game_music(music);
    field["id"] = json!("InGameMusic");
    field["label"] = json!("In-game music");
    field["page"] = json!("Audio");
    rows.push(field);
    let mode = if p.is_score_shuffle() {
        "Shuffle"
    } else if p.is_score_repeat() {
        "Repeat"
    } else {
        "Normal"
    };
    let mut field = select(
        mode,
        ["Normal", "Shuffle", "Repeat"],
        changes.get("Playback"),
        |s| s.to_string(),
        |s| s.to_string(),
        |mode| {
            if p.is_score_shuffle() {
                p.toggle_score_option(true);
            }
            if p.is_score_repeat() {
                p.toggle_score_option(false);
            }
            if mode != "Normal" {
                p.toggle_score_option(mode == "Shuffle");
            }
        },
    )?;
    field["id"] = json!("Playback");
    field["label"] = json!("Playback");
    field["page"] = json!("Audio");
    rows.push(field);
    ensure!(
        changes
            .keys()
            .all(|k| k == LEGACY_DIFFICULTY || rows.iter().any(|r| r["id"] == k.as_str())),
        "Unknown game option"
    );
    // Validate against the controls offered before Apply. Then return the
    // controls that are usable after it, including a last grant just revoked.
    if before.automation_allowed() && !p.automation_allowed()
        && devices.copilots.is_empty() && !devices.other_automation
    {
        rows.retain(|row| row["id"] != "AutomationAllowed");
    }
    Ok((p, rows))
}
