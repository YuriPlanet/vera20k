//! Skirmish shell sprite construction and render pass.
//!
//! Part of the app layer: may depend on ui and render modules. Keeps the
//! `GameScreen::MainMenu` branch in the app facade small.

use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::maps::Maps;
use crate::ui::shell::controller::DialogController;

mod chrome;
mod controls;
mod draw_order;
mod game_options;
mod superweapons;
pub(crate) mod gui_paint;
#[cfg(test)]
use draw_order::{
    SkirmishShellDrawRole, choose_map_modal_semantic_draw_order,
    random_map_setup_semantic_draw_order, skirmish_shell_semantic_draw_order,
    validation_modal_semantic_draw_order,
};
mod in_game_shell;
pub(crate) use in_game_shell::{
    current_in_game_shell_layout, in_game_shell_cursor, in_game_shell_size,
    native_in_game_shell_active, prepare_in_game_pictures,
};
mod pause_menu;
pub(crate) use pause_menu::render_pause_menu_shell;
mod saved_games;
pub(crate) use saved_games::{
    paint_saved_browser, push_saved_browser_box, render_saved_game_shell,
};
mod launcher_options;
pub(crate) use launcher_options::{paint_options_settings, render_launcher_options};
mod modals;
mod network_failure;
pub(crate) use modals::render_saved_game_loading;
pub(crate) use network_failure::render_network_failure;
mod preview;
mod text;

pub(crate) use preview::{is_random_map_sentinel_entry, start_marker_picture};
pub(super) use text::text_covered_by_overlay;

pub(crate) use text::{
    combo_item_label, skirmish_labels, skirmish_right_panel_label_strings,
    skirmish_selected_map_name,
};

/// The IME candidate anchor follows the search text and any active preedit.
pub(crate) fn choose_map_search_ime_area(
    ime: &ImeState,
    bit_font: &BitFont,
    layout: &ChooseMapModalLayout,
    search: &str,
) -> crate::ui::shell::geom::RectPx {
    let display = text::map_search_display(ime, search);
    text::map_search_caret_rect(bit_font, &display, layout.map_search, layout.scale)
        .unwrap_or(layout.map_search)
}

use crate::app::AppState;
use crate::app::frontend::shell_transition::ShellFrameWave;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::{WidePage, beside_panel};
use crate::render::shell_text::ShellTextDraw;
use crate::render::shell_transition_pass::ShellRenderTarget;
use crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas;
#[cfg(test)]
use crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry;
use crate::skirmish_launch::LaunchCountry;
use crate::ui::skirmish_shell::{
    ChooseMapModalLayout, RandomMapSetupLayout, RectPx, SkirmishShellAction, SkirmishShellLayout,
    SkirmishShellState, player_row_visible,
};

use self::chrome::*;
use self::draw_order::ShellDialogChromeProfile;
use self::modals::*;
use self::preview::*;
use self::text::*;

const PRESSED_BUTTON_CONTENT_OFFSET_Y: i32 = 2;
const START_MARKER_OFFSET_X: i32 = -9;
const START_MARKER_OFFSET_Y: i32 = -6;
const BUTTON_DISABLED_ALPHA: f32 = 0x80 as f32 / 255.0;
const SHELL_PARENT_BACKGROUND_DEPTH: f32 = 0.00090;
const SHELL_LOWER_STRIP_DEPTH: f32 = 0.00077;
const SHELL_PREVIEW_BACKDROP_DEPTH: f32 = 0.00059;
const SHELL_PREVIEW_SURFACE_DEPTH: f32 = 0.00058;
const SHELL_CONTROL_DEPTH: f32 = 0.00055;
const SHELL_CONTROL_TEXT_DEPTH: f32 = 0.00039;
const SHELL_SWATCH_DEPTH: f32 = 0.00054;
const SHELL_EDIT_FRAME_DEPTH: f32 = 0.00053;
const SHELL_EDIT_SELECTION_DEPTH: f32 = 0.00040;
const SHELL_EDIT_CARET_DEPTH: f32 = 0.00037;
const SHELL_DROPDOWN_DEPTH: f32 = 0.00034;
const SHELL_DROPDOWN_TEXT_DEPTH: f32 = 0.00029;
/// Software cursor draws on top of everything else on the shell (smallest
/// depth). The original hides the OS cursor and blits the cursor SHP last.
const SHELL_CURSOR_DEPTH: f32 = 0.00001;
const SHELL_LABEL_TEXT_RGB: [f32; 3] = [1.0, 1.0, 0.0];
const SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F: [f32; 3] = [0x9F as f32 / 255.0, 0.0, 0.0];
const COMBODROPWIN_TEXT_INSET_X: i32 = 3;
const COMBODROPWIN_TEXT_TRUNCATION_SCROLLBAR_RESERVE_PX: i32 = 20;
// Owner-draw packed colors are 0x00BBGGRR. Runtime DirectDraw conversion is
// display-format dependent; this renderer uses the decoded source RGB values.
const OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7: [f32; 3] = [
    0xA7 as f32 / 255.0,
    0xBE as f32 / 255.0,
    0xC5 as f32 / 255.0,
];
const OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68: [f32; 3] = [
    0x68 as f32 / 255.0,
    0x7A as f32 / 255.0,
    0x80 as f32 / 255.0,
];
const OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF: [f32; 3] = [1.0, 0.0, 0.0];
const SHELL_DROPDOWN_BG_RGB_PENDING_COMBODROPWIN_SOURCE_CAPTURE: [f32; 3] = [0.015, 0.024, 0.018];
const SHELL_SCROLLBAR_TRACK_RGB_PENDING_SCROLLBAR_SOURCE_CAPTURE: [f32; 3] = [0.035, 0.042, 0.034];
const SHELL_MODAL_BG_RGB: [f32; 3] = [0.020, 0.032, 0.025];
const SHELL_MODAL_PANEL_RGB: [f32; 3] = [0.050, 0.060, 0.044];

pub(crate) fn side_item_data_for_country(country: LaunchCountry) -> i32 {
    i32::from(country.raw_index())
}

pub(crate) fn flag_pcx_for_side_item_data(item_data: i32) -> Option<&'static str> {
    match item_data {
        -3 => Some("obsi.pcx"),
        -2 => Some("rani.pcx"),
        0 => Some("usai.pcx"),
        1 => Some("japi.pcx"),
        2 => Some("frai.pcx"),
        3 => Some("geri.pcx"),
        4 => Some("gbri.pcx"),
        5 => Some("djbi.pcx"),
        6 => Some("arbi.pcx"),
        7 => Some("lati.pcx"),
        8 => Some("rusi.pcx"),
        9 => Some("yrii.pcx"),
        _ => None,
    }
}

fn flag_name_for_country(country: LaunchCountry) -> Option<&'static str> {
    flag_pcx_for_side_item_data(side_item_data_for_country(country))
}

fn flag_name_for_country_choice<'a>(
    catalog: &'a crate::ui::skirmish_shell::CountryMenuCatalog,
    random: bool,
    country: LaunchCountry,
) -> Option<&'a str> {
    catalog.flag_for_choice(random, country).or_else(|| {
        if random {
            flag_pcx_for_side_item_data(-2)
        } else {
            flag_name_for_country(country)
        }
    })
}

/// Each shown row's flag on `0x102`'s widgets: the player's, and each
/// active computer row's in view of `shown` row slots.
fn show_skirmish_flags(
    frontend: &FrontendState,
    dialogs: &mut DialogController,
    maps: &Maps,
    root: vera20k_gui::NodeId,
    shown: usize,
) {
    let shell = &frontend.skirmish_shell_state;
    let entries = maps.catalog().shell_maps();
    let flag = |slot: usize| {
        if slot == 0 {
            // VERA: an observing player shows the network rooms' observer flag.
            if shell.player_observer {
                return flag_pcx_for_side_item_data(-3);
            }
            let (random, country) = (shell.player_country_random, shell.player_country);
            return flag_name_for_country_choice(&shell.country_catalog, random, country);
        }
        let (_, row, opponent) = shell.paged_opponents(shown).find(|(at, ..)| *at == slot)?;
        if !player_row_visible(shell, entries, row) || !opponent.is_active() {
            return None;
        }
        let (random, country) = (opponent.country_random, opponent.country);
        flag_name_for_country_choice(&shell.country_catalog, random, country)
    };
    let gui = dialogs.gui_mut();
    crate::ui::skirmish_shell::page::show_flags(gui, root, flag);
}

/// Depth of `0x6B`'s slide column, with the steady chooser buttons.
const CHOOSE_MAP_COLUMN_DEPTH: f32 = SHELL_DROPDOWN_DEPTH - 0.00011;

/// The top panel and the column: while a slide runs, the art the engine
/// draws in their place (map button, top panel, warning display and the
/// whole tile column, `0x006071E0`), else the dialog's steady top.
fn push_panel_chrome(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
    wave: Option<&ShellFrameWave>,
    profile: ShellDialogChromeProfile,
    column_depth: f32,
) {
    match wave {
        Some(wave) => {
            push_slide_panel_art(out, atlas, layout, &wave.panel_art());
            push_slide_column(out, atlas, layout, &wave.button_draws(), column_depth);
        }
        None => push_steady_optional_chrome_instances(out, atlas, layout, profile),
    }
}

/// The wide pages' monitor, showing `frame`.
fn push_wide_monitor(
    out: &mut Vec<SpriteInstance>,
    layout: &SkirmishShellLayout,
    frame: Option<crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry>,
) {
    if let Some((monitor, frame)) = layout.warning_monitor.zip(frame) {
        let depth = SHELL_CONTROL_DEPTH;
        push_flag_entry_clipped_centered(out, frame, monitor, layout.scale, depth);
    }
}

fn build_skirmish_shell_instances(
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
    choose_map_layout: Option<&ChooseMapModalLayout>,
    // The seed browser covers `0x105`.
    seed_layout: Option<&crate::ui::skirmish_shell::SavedSeedLayout>,
    setup_layout: Option<&RandomMapSetupLayout>,
    // VERA's Setups page covers `0x102`.
    setups_layout: Option<&crate::ui::skirmish_shell::SavedSeedLayout>,
    shell: &SkirmishShellState,
    wave: Option<&ShellFrameWave>,
    leaving: bool,
    // The wide page's monitor frame.
    monitor: Option<crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry>,
    // `0x102`'s widgets as the GUI paints them (the computer rows'
    // scrollbar and the flags among them).
    page: impl IntoIterator<Item = SpriteInstance>,
) -> Vec<SpriteInstance> {
    let mut instances = Vec::new();
    // Every page of the family starts with the right panel and the lower
    // strip; only `0x102` and the Setups over it shutter the panel's slots.
    let frame10 = choose_map_layout.is_none() && right_panel_frame10_overlay_active(shell);
    push_right_panel_base_instances(&mut instances, atlas, layout, frame10);
    push_lower_strip_instance(&mut instances, atlas, layout);

    if let Some(choose_map_layout) = choose_map_layout {
        // The setup dialog REPLACES the chooser rather than overlaying it: the
        // original hides/suspends the chooser while 0x105 is up. Drawing both
        // collides their listboxes, labels and button captions.
        // The browser paints over this from its tree.
        if let Some(seed_layout) = seed_layout {
            if seed_layout.is_wide() {
                modals::push_wide_shades(&mut instances, atlas, &[seed_layout.list]);
                push_wide_monitor(&mut instances, layout, monitor);
            } else {
                push_choose_map_background_instances(
                    &mut instances,
                    atlas,
                    layout,
                    choose_map_layout,
                    1.0,
                );
            }
        } else if let Some(setup_layout) =
            setup_layout.filter(|_| shell.random_map_setup_modal.is_some())
        {
            if !setup_layout.is_wide() {
                push_generic_shell_background_instances(&mut instances, atlas, layout);
            } else if !leaving {
                let ground = setup_layout.options_ground();
                modals::push_wide_shades(&mut instances, atlas, &[ground]);
            }
            // `0x105`'s slides draw the top panel and the column like `0x6B`'s;
            // the slide-out repaint blanks every child. Its widgets paint
            // from its tree, the Advanced scrollbar and progress well too.
            let profile = ShellDialogChromeProfile::RandomMapSetup0x105;
            push_panel_chrome(
                &mut instances,
                atlas,
                layout,
                wave,
                profile,
                CHOOSE_MAP_COLUMN_DEPTH,
            );
            if !leaving {
                push_wide_monitor(&mut instances, layout, monitor);
            }
        } else {
            if !choose_map_layout.is_wide() {
                push_choose_map_background_instances(
                    &mut instances,
                    atlas,
                    layout,
                    choose_map_layout,
                    modals::CHOOSE_MAP_BACKGROUND_BRIGHTNESS,
                );
            } else if !leaving {
                push_wide_choose_map_list_shades(&mut instances, atlas, choose_map_layout);
            }
            // `0x6B`'s slides draw the top panel and the column like `0x102`'s
            // (no map button); the slide-out repaint blanks every child.
            let profile = ShellDialogChromeProfile::ChooseMap0x6b;
            push_panel_chrome(
                &mut instances,
                atlas,
                layout,
                wave,
                profile,
                CHOOSE_MAP_COLUMN_DEPTH,
            );
            if !leaving {
                push_choose_map_modal_control_instances(
                    &mut instances,
                    atlas,
                    choose_map_layout,
                    wave.is_none(),
                );
                push_wide_monitor(&mut instances, layout, monitor);
            }
        }
        return instances;
    }

    // VERA's Setups page covers `0x102` as the seed browser covers `0x105`:
    // the panel, the strip, the page background, then the browser. The
    // panel keeps `0x102`'s top art, the map button framing the preview.
    if let Some(setups_layout) = setups_layout {
        if setups_layout.is_wide() {
            modals::push_wide_shades(&mut instances, atlas, &[setups_layout.list]);
        } else {
            push_generic_shell_background_instances(&mut instances, atlas, layout);
        }
        push_steady_optional_chrome_instances(
            &mut instances,
            atlas,
            layout,
            ShellDialogChromeProfile::SkirmishSetup0x102,
        );
        push_wide_monitor(&mut instances, layout, monitor);
        return instances;
    }

    // Dialog 0x102 selects its background by the persisted shell style. YR's
    // small shape is shared with RA2 but its context palette is not. The
    // wide page draws it blurred, from its own texture, under this batch.
    if let Some(background) =
        offline_setup_background_entry(atlas, layout).filter(|_| !layout.is_wide())
    {
        let (x, y) = layout
            .scale
            .dialog_origin_or((layout.screen.x, layout.screen.y));
        push_entry_grown(
            &mut instances,
            background,
            x,
            y,
            layout.scale,
            SHELL_PARENT_BACKGROUND_DEPTH,
        );
    }

    const RIGHT_PANEL_BUTTON_DEPTH: f32 = 0.00059;
    let profile = ShellDialogChromeProfile::SkirmishSetup0x102;
    push_panel_chrome(
        &mut instances,
        atlas,
        layout,
        wave,
        profile,
        RIGHT_PANEL_BUTTON_DEPTH,
    );
    // The teardown slide repaints the dialog over every child and runs to its
    // end without dispatching messages (`0x00622C4F`, `0x006071E0`): only the
    // dialog's own paint and the button frames show.
    if leaving {
        return instances;
    }

    push_wide_monitor(&mut instances, layout, monitor);

    // The widgets, the name box among them, follow the parent background:
    // this batch has no depth test and paints in queue order.
    instances.extend(page);
    instances
}

pub(crate) fn render_skirmish_shell(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<SkirmishShellAction> {
    let color = state.renderer.shell_surface_presenter.source_render_view();
    let depth = state.renderer.depth_target.surface_view().clone();
    let action = render_skirmish_shell_to_target(
        state,
        encoder,
        ShellRenderTarget {
            color: &color,
            depth: &depth,
        },
    )?;
    state
        .renderer
        .shell_surface_presenter
        .encode_present(encoder, destination);
    Ok(action)
}

pub(crate) fn render_skirmish_shell_to_target(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    target: ShellRenderTarget<'_>,
) -> anyhow::Result<SkirmishShellAction> {
    // Collect whatever the generator has produced before laying anything out,
    // so each in-progress preview lands on the next frame drawn and the frame
    // that clears "Working / Please Wait" is the one showing the finished map.
    // While a job is in flight the shell keeps asking for frames -- nothing else
    // is driving redraws, and without this the dialog would freeze on the first
    // "working" frame until the player moved the mouse. An OK that waited
    // for the map begins its teardown slide here, before the frame lays
    // anything out.
    let (changed, step) = crate::app::App::poll_random_map_generation(
        &mut state.frontend,
        &mut state.match_state.sim_runtime,
        &mut state.process_assets,
        &state.random,
    );
    if let Some(step) = step {
        crate::app::App::apply_step(state, step);
    }
    if changed || state.frontend.random_map_generation.is_some() {
        state.platform.window.request_redraw();
    }
    crate::app::frontend::shell_layout::sync_skirmish_wide(
        &state.renderer,
        &state.frontend.screen,
        state.frontend.shell_route,
        &mut state.frontend.skirmish_shell_state,
        &state.maps,
        &state.settings,
    );
    let layout = crate::app::frontend::shell_layout::skirmish_layout(
        &state.renderer,
        &state.frontend.screen,
        &state.frontend.skirmish_shell_state,
        &state.maps,
    );
    let choose_map_layout = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal
        .as_ref()
        .map(|_| {
            crate::app::frontend::shell_layout::choose_map_layout(
                &state.renderer,
                &state.frontend.screen,
                state.frontend.shell_route,
                &state.frontend.skirmish_shell_state,
            )
        });
    // `0x105` and the seed browser each replace the page beneath them, and both
    // the sprite pass and the text pass need the same rects: one layout per page
    // per frame, from the same seam the input handlers read.
    let seed_layout = state
        .frontend
        .skirmish_shell_state
        .saved_seed_browser
        .as_ref()
        .map(|browser| {
            crate::app::frontend::shell_layout::saved_seed_layout(
                &state.renderer,
                &state.frontend.screen,
                state.frontend.shell_route,
                &state.frontend.skirmish_shell_state,
                browser.mode,
            )
        });
    let setups_layout = state
        .frontend
        .skirmish_shell_state
        .setups_browser
        .as_ref()
        .map(|_| {
            crate::app::frontend::shell_layout::setups_layout(
                &state.renderer,
                &state.frontend.screen,
                state.frontend.shell_route,
                &state.frontend.skirmish_shell_state,
            )
        });
    let setup_layout = state
        .frontend
        .skirmish_shell_state
        .random_map_setup_modal
        .as_ref()
        .map(|_| {
            crate::app::frontend::shell_layout::random_map_setup_layout(
                &state.renderer,
                &state.frontend.screen,
                state.frontend.shell_route,
                &state.frontend.skirmish_shell_state,
            )
        });
    let validation = state.frontend.skirmish_shell_state.validation_modal.clone();
    // `ShellMessageBox__Run` draws the empty backdrop before its box
    // (`0x005D3514`): while a box is up the dialog behind does not show.
    let message_box = state
        .frontend
        .skirmish_shell_state
        .choose_map_modal
        .as_ref()
        .and_then(|modal| modal.message_box);
    let message_box_up = validation.is_some() || message_box.is_some();
    // The boxes on their widgets on the shell controller before they paint,
    // Use Map's raised as its input raises it.
    let prompt_box = message_box
        .as_ref()
        .map(|prompt| shell_box::choose_map_prompt_shell_box(&state.maps, &state.strings, prompt));
    let size = shell_box::render_size(&state.renderer, &state.frontend.screen);
    let validation_parts = validation
        .as_ref()
        .map(|b| shell_box::skirmish_parts(b, size));
    let prompt_parts = prompt_box
        .as_ref()
        .map(|b| shell_box::skirmish_parts(b, size));
    {
        let controller = &mut state.dialogs;
        if let Some(prompt_box) = prompt_box.as_ref() {
            crate::app::App::raise_choose_map_prompt(controller, prompt_box.dialog);
        }
        for (open, parts) in [
            (validation.as_ref(), validation_parts.as_ref()),
            (prompt_box.as_ref(), prompt_parts.as_ref()),
        ] {
            if let (Some(open), Some(parts)) = (open, parts) {
                crate::ui::shell::menu_page::sync_box(controller, open, parts);
            }
        }
    }
    let action = SkirmishShellAction::None;

    if state.shell_art.skirmish_chrome().is_none() {
        clear_shell_target(encoder, target);
        return Ok(action);
    }

    let exit_wave = crate::app::frontend::shell_transition::skirmish_slide_target(
        &state.frontend.skirmish_shell_state,
    )
    .and_then(|kind| {
        crate::app::frontend::shell_transition::shell_exit_wave(&state.frontend.shell_exit, kind)
    })
    .cloned();
    let leaving = exit_wave.is_some();
    let wave = exit_wave.or_else(|| state.frontend.shell_first_paint_slide.clone());
    // Every slide tick blits the top panel and the tile column from the
    // dialog's own surface (`0x00607EC8`, `0x00607EF1` with record `+0xD5`),
    // so no right-panel child shows while either slide runs.
    let sliding = wave.is_some();
    let setup_layout = setup_layout.as_ref();
    // While the setup dialog is up it owns the preview box, so the image goes in
    // its own 0x468 rect rather than the chooser's.
    let setup_preview_rect = setup_layout.map(|layout| layout.preview);
    let preview_rect = setup_preview_rect
        .or_else(|| choose_map_layout.as_ref().map(|layout| layout.preview))
        .or_else(|| {
            // Setups has no room for `0x102`'s large one under its list.
            let (w, h) = (layout.screen.w as u32, layout.screen.h as u32);
            (setups_layout.is_some() && layout.keeps_monitor())
                .then(|| crate::ui::skirmish_shell::compute_wide_side_preview(w, h))
                .flatten()
        })
        .unwrap_or(layout.map_preview);
    ensure_selected_preview_texture(
        &state.platform,
        &state.config,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.maps,
        &state.process_assets,
        &state.settings,
        preview_rect,
    );
    let zoom_layout = ensure_zoom_texture(
        &state.platform,
        &state.config,
        &state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.dialogs,
        &state.maps,
        &state.match_state.input,
        &state.process_assets,
        &state.strings,
        layout.scale,
        !sliding && !leaving && !message_box_up,
    );
    // The preview's ensures leave the chrome checked above as it was.
    let Some(atlas) = state.shell_art.skirmish_chrome() else {
        clear_shell_target(encoder, target);
        return Ok(action);
    };
    let selected_entry = preview::preview_map_idx(&state.frontend, &state.maps)
        .and_then(|index| state.maps.catalog().shell_maps().get(index));
    // Read the picture's run here, while only the catalog is borrowed: the
    // page paints and mutates its own state before the text is collected.
    // Only Android's box says what it waits for, as its helper waits for the
    // page's entrance before it starts; elsewhere the box stays plain.
    let hd_picture_pending = cfg!(target_os = "android")
        && preview::selected_record_file_name(&state.frontend, &state.maps)
            .is_some_and(|name| crate::app::map_picture::drawing_map(state.maps.pictures(), name));
    // The waiting line's rect, at the top of the preview box; its plate goes in
    // with the markers, the text later with the other shell text.
    let hd_status_rect = hd_picture_pending.then(|| {
        let scale = layout.scale.factor();
        let inset = (6.0 * scale).round() as i32;
        RectPx::new(
            preview_rect.x + inset,
            preview_rect.y + inset,
            (preview_rect.w - 2 * inset).max(1),
            (22.0 * scale).round() as i32,
        )
    });
    // A generated preview carries its red squares (0x00641140) and also gets
    // the numbered markers from the last Generate's header: the setup dialog
    // paints them (0x00596ACD), and selecting the sentinel copies the header
    // back first (0x0058BB30 at 0x005E67ED/0x006AEE9C).
    // RESIDUAL: native also numbers its in-progress redraws, from the previous
    // header until 0x00594EE3 runs; VERA draws none while generating.
    let setup_modal = state
        .frontend
        .skirmish_shell_state
        .random_map_setup_modal
        .as_ref();
    let random_preview = setup_modal.is_some_and(|modal| !modal.generating)
        || (setup_modal.is_none() && selected_entry.is_some_and(is_random_map_sentinel_entry));
    let selected_preview_bounds = start_marker_bounds(
        random_preview.then(|| state.frontend.random_map_retention.generated_header()),
        selected_entry
            .filter(|_| setup_modal.is_none())
            .and_then(|entry| entry.preview_source_bounds.as_ref()),
    );
    let selected_preview_bounds = selected_preview_bounds.as_ref();
    let fitted_preview_rect = state.shell_art.map_preview().map(|preview| {
        let (width, height) = preview.size();
        aspect_fit_rect(preview_rect, width, height)
    });
    let projected_start_positions = selected_preview_bounds
        .zip(fitted_preview_rect)
        .map(|(bounds, rect)| project_preview_start_positions(bounds, rect))
        .unwrap_or_default();
    let zoom = zoom_layout.as_ref().map(|zoom_layout| {
        zoom_draws(
            &state.renderer,
            &state.frontend.screen,
            atlas,
            zoom_layout,
            selected_preview_bounds,
            layout.scale,
        )
    });
    // The map preview static and its markers sit in the top panel.
    let draw_start_marker_overlays = !sliding
        && !message_box_up
        && should_draw_start_marker_overlays(fitted_preview_rect, &projected_start_positions);
    let preview_instance = state
        .shell_art
        .map_preview()
        .filter(|_| !sliding && !message_box_up)
        .and_then(|preview| {
            let (width, height) = preview.size();
            build_preview_surface_instance(preview_rect, width, height)
        });
    let preview_buffer = preview_instance.as_ref().and_then(|instance| {
        state
            .renderer
            .batch_renderer
            .create_instance_buffer(&state.renderer.gpu, &[*instance])
    });
    let mut marker_instances = Vec::new();
    // A dark plate behind the waiting line: the shell's yellow over bright map
    // art needs one, and it sits under the line but over the picture.
    if let (true, Some(rect), Some(pixel)) = (
        !sliding && !message_box_up,
        hd_status_rect,
        atlas.white_pixel,
    ) {
        let pad = (4.0 * layout.scale.factor()).round() as i32;
        marker_instances.push(crate::render::shell_paint::quad(
            [(rect.x - pad) as f32, (rect.y - pad) as f32],
            [(rect.w + 2 * pad) as f32, (rect.h + 2 * pad) as f32],
            (pixel.uv_origin, pixel.uv_size),
            [0.0, 0.0, 0.0],
            0.55,
            0.00035,
        ));
    }
    let mut marker_label_instances = Vec::new();
    if draw_start_marker_overlays {
        let (positions, scale) = (&projected_start_positions, layout.scale);
        push_start_marker_sprites(&mut marker_instances, atlas, positions, scale, 0.00056);
        push_start_marker_labels(
            &mut marker_label_instances,
            &state.renderer.bit_font,
            positions,
            scale,
            0.00040,
        );
    }
    let marker_buffer = state
        .renderer
        .batch_renderer
        .create_instance_buffer(&state.renderer.gpu, &marker_instances);

    let parent_showing =
        !message_box_up && choose_map_layout.is_none() && setups_layout.is_none() && !leaving;
    // `0x102`'s widgets, synced to the session, through the shared painter;
    // an open list goes over every dialog text.
    let page_root = parent_showing
        .then(|| {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::App::sync_skirmish_page(
                &state.renderer,
                &state.frontend,
                &mut state.dialogs,
                &state.maps,
                rules,
                &state.strings,
            )
        })
        .flatten();
    if let Some(root) = page_root {
        show_skirmish_flags(
            &state.frontend,
            &mut state.dialogs,
            &state.maps,
            root,
            layout.shown_rows,
        );
    }
    let mut page_paint = page_root.map_or_else(Default::default, |root| {
        let gui = state.dialogs.gui();
        // While a slide runs the column's art covers the buttons.
        let buttons = match sliding {
            true => gui_paint::ButtonArt::Host,
            false => gui_paint::ButtonArt::Panel,
        };
        // The name box's caret holds steady while it has the focus.
        let caret_of = |node| gui.focus() == Some(node);
        // VERA's Quick Team Setup and Bulk Seat Actions: a greyed item or
        // heading in the disabled colour (packed `0x0000009F`).
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let labels = skirmish_labels(&state.frontend, &state.maps, rules, &state.strings);
        let menu_rows = |id: i32| {
            let rows = crate::ui::skirmish_shell::page::menu_rows(
                &state.frontend.skirmish_shell_state,
                state.maps.catalog().shell_maps(),
                &labels,
                u16::try_from(id).ok()?,
            )?;
            let packed = |pickable| if pickable { u32::MAX } else { 0x0000_009F };
            Some(
                rows.into_iter()
                    .map(|(text, pickable)| (text, packed(pickable)))
                    .collect(),
            )
        };
        // VERA's computer-row scrollbar only scrolls: its list has no rows.
        let scroll = crate::ui::skirmish_shell::page::OPPONENT_SCROLL;
        let cells_of = |id: i32| (id == i32::from(scroll)).then(Vec::<gui_paint::CellRow>::new);
        let start_or_team = crate::ui::skirmish_shell::page::is_start_or_team;
        let centred_faces = layout
            .is_wide()
            .then_some(&start_or_team as &dyn Fn(i32) -> bool);
        let style = gui_paint::GuiStyle {
            buttons,
            caret_of: Some(&caret_of),
            rows_of: Some(&menu_rows),
            cells_of: Some(&cells_of),
            centred_faces,
            skirmish_lists: true,
            ..Default::default()
        };
        // The scrollbar (first in the tree) stands clear of the widgets; the
        // row flags (last) paint over them.
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        gui_paint::paint_gui_with(
            &state.platform.ime,
            &state.renderer.bit_font,
            &state.shell_art,
            &state.dialogs,
            rules,
            &state.strings,
            atlas,
            gui,
            root,
            layout.scale,
            &[],
            style,
        )
    });
    // The chooser, `0x105`, or the saved-file browser over either page.
    let shell = &state.frontend.skirmish_shell_state;
    let dialog_paint = match (choose_map_layout.as_ref(), seed_layout.as_ref()) {
        _ if message_box_up => None,
        (Some(_), Some(seed_layout)) => shell.saved_seed_browser.as_ref().map(|browser| {
            let (key, fallback) = browser.mode.title_label();
            let title = state.strings.label(key, fallback);
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            saved_games::seed_browser_paint(
                &state.platform.ime,
                &state.renderer,
                &state.shell_art,
                &state.dialogs,
                rules,
                &state.strings,
                atlas,
                seed_layout,
                browser,
                &title,
            )
        }),
        (Some(_), None) if leaving => None,
        (Some(choose_map_layout), None) => match setup_layout {
            Some(setup_layout) => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                text::random_map_paint(
                    &state.platform.ime,
                    &state.renderer.bit_font,
                    &state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    rules,
                    &state.strings,
                    atlas,
                    setup_layout,
                    sliding,
                )
            }
            None => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                text::choose_map_paint(
                    &state.platform.ime,
                    &state.renderer.bit_font,
                    &state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.maps,
                    rules,
                    &state.strings,
                    atlas,
                    choose_map_layout,
                    sliding,
                )
            }
        },
        (None, _) => setups_layout
            .as_ref()
            .zip(shell.setups_browser.as_ref())
            .map(|(setups_layout, browser)| {
                let title = crate::i18n::tr("VERA:SetupsTitle");
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                saved_games::seed_browser_paint(
                    &state.platform.ime,
                    &state.renderer,
                    &state.shell_art,
                    &state.dialogs,
                    rules,
                    &state.strings,
                    atlas,
                    setups_layout,
                    browser,
                    &title,
                )
            }),
    };
    let validation_ok_pressed = state.dialogs.top_id()
        == Some(crate::ui::shell::descriptor::DialogResourceId(0x00CE))
        && crate::ui::shell::menu_page::pressed_id(
            &state.dialogs,
            crate::ui::shell::descriptor::DialogResourceId(0x00CE),
        ) == Some(crate::ui::shell::modal::control::OK);
    let validation_pressed =
        |id| validation_ok_pressed && id == crate::ui::shell::modal::control::OK;
    let validation_look = BoxLook::skirmish(atlas.mode_two_dialog_background(None));
    // Each box paints once: its sprites go in here, its texts after the
    // dialog's below.
    let mut validation_draw =
        validation
            .as_ref()
            .zip(validation_parts.as_ref())
            .map(|(validation, parts)| {
                let tree = controller_tree(&state.dialogs, validation.dialog);
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                shell_box::skirmish_box(
                    &state.platform.ime,
                    &state.renderer.bit_font,
                    &state.shell_art,
                    &state.dialogs,
                    rules,
                    &state.strings,
                    Some(atlas),
                    tree,
                    validation,
                    parts,
                    validation_pressed,
                    validation_look,
                )
            });
    let mut prompt_draw = message_box
        .as_ref()
        .zip(prompt_box.as_ref())
        .zip(prompt_parts.as_ref())
        .map(|((prompt, prompt_box), parts)| {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            shell_box::choose_map_prompt_box(
                &state.platform.ime,
                &state.renderer.bit_font,
                &state.shell_art,
                &state.dialogs,
                &state.maps,
                rules,
                &state.strings,
                Some(atlas),
                prompt,
                prompt_box,
                parts,
            )
        });
    let shown_page = if setups_layout.is_some() {
        WidePage::Setups
    } else if choose_map_layout.is_none() {
        WidePage::Skirmish
    } else if setup_layout.is_some() || seed_layout.is_some() {
        match state.frontend.shell_route {
            crate::app::shell_route::ShellRoute::NetworkSetup => WidePage::RoomRandomMap,
            _ => WidePage::RandomMap,
        }
    } else {
        WidePage::ChooseMap
    };
    let large_preview_showing = layout.keeps_monitor() && !message_box_up && !leaving;
    // As on the main menu, the first frame stands while a slide runs.
    let monitor = large_preview_showing
        .then(|| {
            state.frontend.shell_monitor.paint(
                crate::util::time::Instant::now(),
                atlas.launcher_warning_frames.len(),
                !sliding,
            )
        })
        .flatten()
        .and_then(|frame| atlas.launcher_warning_frames.get(frame).copied());
    let mut instances = if message_box_up {
        let mut instances = Vec::new();
        push_message_box_backdrop_instances(&mut instances, atlas, &layout);
        if let Some(draw) = validation_draw.as_mut() {
            draw.push_sprites(&mut instances);
        }
        if let Some(draw) = prompt_draw.as_mut() {
            draw.push_sprites(&mut instances);
        }
        instances
    } else {
        build_skirmish_shell_instances(
            atlas,
            &layout,
            choose_map_layout.as_ref(),
            seed_layout.as_ref(),
            setup_layout,
            setups_layout.as_ref(),
            &state.frontend.skirmish_shell_state,
            wave.as_ref(),
            leaving,
            monitor,
            page_paint.lane(Material::Controls).copied(),
        )
    };
    // Choose Map's, `0x105`'s or a browser's widgets over their art.
    let mut dialog_paint = dialog_paint.unwrap_or_default();
    instances.extend(dialog_paint.lane(Material::Controls).copied());
    // Clear of the lists and the preview, and under every text.
    if let Some(chooser) = choose_map_layout
        .as_ref()
        .filter(|chooser| chooser.is_wide() && shown_page == WidePage::ChooseMap)
        .filter(|_| !message_box_up && !leaving)
    {
        modals::push_wide_choose_map_text_shades(
            &mut instances,
            atlas,
            &state.renderer.bit_font,
            &state.dialogs,
            chooser,
        );
    }
    // The large preview has no panel art round it, so it has a box of
    // its own, which stands while the map has no picture.
    let boxed_preview = large_preview_showing && !sliding;
    if preview_instance.is_some() || boxed_preview {
        push_solid_rect(
            &mut instances,
            atlas,
            preview_rect,
            [0.0, 0.0, 0.0],
            SHELL_PREVIEW_BACKDROP_DEPTH,
        );
    }
    if boxed_preview {
        push_rect_outline(
            &mut instances,
            atlas,
            preview_rect,
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7,
            SHELL_PREVIEW_BACKDROP_DEPTH,
        );
    }
    // ComboDropWin is a popup over the dialog: its frame and rows go after
    // every dialog text, which this unbuffered pass paints in queue order.
    // VERA's Game Options box takes the same place; the two never show at
    // once, as each takes every press while it is open.
    let mut dropdown_instances = page_paint.take_lane(Material::Popup);
    dialog_paint.drain_lane(Material::Popup, &mut dropdown_instances);
    let mut dropdown_text_draws = page_paint.popup_texts;
    dropdown_text_draws.append(&mut dialog_paint.popup_texts);
    if parent_showing {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        game_options::push_game_options_box(
            &mut dropdown_instances,
            &mut dropdown_text_draws,
            &state.platform.ime,
            &state.renderer.bit_font,
            &state.shell_art,
            &state.frontend,
            &mut state.dialogs,
            rules,
            &state.strings,
            atlas,
            &crate::ui::skirmish_shell::game_options::GameOptionsLayout::over(&layout),
        );
        superweapons::push_superweapon_box(
            &mut dropdown_instances,
            &mut dropdown_text_draws,
            &state.platform.ime,
            &state.renderer.bit_font,
            &state.shell_art,
            state.frontend.skirmish_shell_state.superweapons.as_ref(),
            &mut state.dialogs,
            rules,
            &state.strings,
            atlas,
            &crate::ui::skirmish_shell::superweapons::SuperweaponLayout::over(&layout),
        );
    }
    let parent_statics = if parent_showing {
        text::paint_skirmish_statics(&mut state.frontend.skirmish_shell_state, &layout, sliding)
    } else {
        Vec::new()
    };
    let mut shell_draws = if parent_showing {
        build_shell_text_draws(
            &state.renderer.bit_font,
            &layout,
            &parent_statics,
            page_paint.texts,
        )
    } else {
        Vec::new()
    };
    shell_draws.append(&mut dialog_paint.texts);
    if let Some(draw) = prompt_draw.as_mut() {
        draw.push_texts(&mut shell_draws, true);
    }
    if let Some(draw) = validation_draw.as_mut() {
        draw.push_texts(&mut shell_draws, false);
    }
    // The picture's own run draws out of sight, so the page says what it waits
    // for: one line at the top of the preview box while that map's request is
    // outstanding, gone as soon as the picture arrives or times out.
    if !sliding
        && !message_box_up
        && let Some(at) = hd_status_rect
    {
        shell_draws.push(crate::render::shell_text::draw_in_rect_scaled(
            &state.renderer.bit_font,
            &crate::i18n::tr("VERA:MapPictureRendering"),
            crate::render::shell_text::TextRect::of(at),
            [1.0, 1.0, 0.0],
            crate::ui::shell::geom::ShellAlign::V_CENTER,
            [1.0, 1.0],
            0.00030,
            layout.scale.factor(),
        ));
    }
    let marker_label_buffer = state
        .renderer
        .batch_renderer
        .create_instance_buffer(&state.renderer.gpu, &marker_label_instances);
    state.renderer.batch_renderer.update_camera(
        &state.renderer.gpu,
        state
            .renderer
            .window_chrome_width(&state.frontend.screen) as f32,
        state
            .renderer
            .window_chrome_height(&state.frontend.screen) as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );

    let Some((buffer, count)) = state
        .renderer
        .batch_renderer
        .create_instance_buffer(&state.renderer.gpu, &instances)
    else {
        clear_shell_target(encoder, target);
        return Ok(action);
    };
    let scissored_text_buffers: Vec<_> = shell_draws
        .iter()
        .map(|d| {
            state
                .renderer
                .batch_renderer
                .create_instance_buffer(&state.renderer.gpu, &d.instances)
        })
        .collect();
    let dropdown_buffer = state
        .renderer
        .batch_renderer
        .create_instance_buffer(&state.renderer.gpu, &dropdown_instances);
    let dropdown_text_buffers: Vec<_> = dropdown_text_draws
        .iter()
        .map(|d| {
            state
                .renderer
                .batch_renderer
                .create_instance_buffer(&state.renderer.gpu, &d.instances)
        })
        .collect();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let cursor_instances: Vec<SpriteInstance> = crate::app::frontend::shell_cursor::software_cursor(
        &mut state.platform,
        &state.renderer,
        &state.shell_art,
        &state.frontend,
        &state.movie_player,
        &state.movies,
        &state.shell_layout,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.settings,
        &state.saved_games,
        SHELL_CURSOR_DEPTH,
    )
    .map(|(_, instance)| instance)
    .into_iter()
    .collect();
    let wide_background = layout
        .is_wide()
        .then(|| {
            let renderer = &state.renderer;
            let (gpu, batch) = (&renderer.gpu, &renderer.batch_renderer);
            let blurred = match shown_page {
                WidePage::Skirmish => &atlas.wide_background,
                WidePage::ChooseMap => &atlas.wide_choose_map_background,
                _ => &atlas.wide_shell_background,
            };
            let picture = atlas.wide_pictures.get(gpu, batch, shown_page);
            let area = beside_panel(layout.right_panel.top.x, layout.scale);
            let blurred = blurred.as_ref();
            picture
                .map(|picture| (picture, area))
                .or(blurred.map(|background| (background, layout.screen)))
        })
        .flatten()
        .and_then(|(background, area)| {
            let instance = background.instance(area, SHELL_PARENT_BACKGROUND_DEPTH);
            let buffer = state
                .renderer
                .batch_renderer
                .create_instance_buffer(&state.renderer.gpu, &[instance])?;
            Some((background, buffer))
        });
    let cursor_buffer = state
        .renderer
        .batch_renderer
        .create_instance_buffer(&state.renderer.gpu, &cursor_instances);
    let zoom_buffers = zoom.as_ref().map(|zoom| zoom.buffers(&state.renderer));
    // Default-cursor frame-0 texture, borrowed for the duration of the pass.
    let cursor_texture = state
        .match_state
        .match_presentation
        .shell_cursor()
        .and_then(|cursor| cursor.get(crate::app::types::CursorId::Default))
        .and_then(|sequence| sequence.frames.first())
        .map(|frame| &frame.texture);

    // A game room's Choose Map is one of the online client's screens.
    let smooth_art = state
        .settings
        .draws_smooth_online_menus(state.shell_layout.native_controls())
        && state.frontend.shell_route == crate::app::shell_route::ShellRoute::NetworkSetup;
    let mut pass = begin_shell_pass(encoder, target, "Skirmish Shell");
    if let Some((background, (buffer, count))) = wide_background.as_ref() {
        state.renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            background.batch_texture(),
            buffer,
            *count,
        );
    }
    state.renderer.batch_renderer.draw_chrome(
        &mut pass,
        &atlas.texture,
        &buffer,
        count,
        smooth_art,
    );
    if let (Some(preview), Some((buffer, count))) =
        (state.shell_art.map_preview(), preview_buffer.as_ref())
    {
        state.renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            preview.texture(),
            buffer,
            *count,
        );
    }
    if let Some((buffer, count)) = marker_buffer.as_ref() {
        state.renderer.batch_renderer.draw_chrome(
            &mut pass,
            &atlas.texture,
            buffer,
            *count,
            smooth_art,
        );
    }
    if let Some((buffer, count)) = marker_label_buffer.as_ref() {
        state.renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            state.renderer.bit_font.atlas(),
            buffer,
            *count,
        );
    }
    let target = state.renderer.window_chrome_size(&state.frontend.screen);
    crate::render::shell_text::draw_clipped(
        &mut pass,
        &state.renderer.batch_renderer,
        state.renderer.bit_font.atlas(),
        &shell_draws,
        &scissored_text_buffers,
        target,
    );
    pass.set_scissor_rect(0, 0, target.0, target.1);
    if let Some((buffer, count)) = dropdown_buffer.as_ref() {
        state.renderer.batch_renderer.draw_chrome(
            &mut pass,
            &atlas.texture,
            buffer,
            *count,
            smooth_art,
        );
    }
    crate::render::shell_text::draw_clipped(
        &mut pass,
        &state.renderer.batch_renderer,
        state.renderer.bit_font.atlas(),
        &dropdown_text_draws,
        &dropdown_text_buffers,
        target,
    );
    // Reset scissor to full render so any subsequent draws / passes aren't clipped.
    pass.set_scissor_rect(0, 0, target.0, target.1);
    if let Some(buffers) = zoom_buffers.as_ref() {
        draw_zoom(
            &mut pass,
            &state.renderer,
            state.shell_art.map_preview(),
            atlas,
            buffers,
        );
    }
    // Software cursor draws last, on top of all chrome/controls/modals.
    if let (Some((buffer, count)), Some(texture)) = (cursor_buffer.as_ref(), cursor_texture) {
        state
            .renderer
            .batch_renderer
            .draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    drop(pass);

    Ok(action)
}

fn clear_shell_target(encoder: &mut wgpu::CommandEncoder, target: ShellRenderTarget<'_>) {
    begin_shell_pass(encoder, target, "Skirmish Shell Clear");
}

/// A pass over the shell target, its colour and depth cleared.
fn begin_shell_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: ShellRenderTarget<'_>,
    label: &str,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target.color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target.depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn paint_map_dialog_statics(
    font: &BitFont,
    labels: &[crate::render::shell_paint::PaintLabel<'_>],
    scale: crate::ui::shell::geom::ShellScale,
) -> Vec<ShellTextDraw> {
    crate::render::shell_paint::paint_labels_at_depth_scaled(
        font,
        labels,
        SHELL_DROPDOWN_TEXT_DEPTH - 0.00008,
        scale.factor(),
    )
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::compute_layout;

    #[test]
    fn preview_backdrop_sits_behind_fitted_preview_surface() {
        const { assert!(SHELL_PREVIEW_BACKDROP_DEPTH > SHELL_PREVIEW_SURFACE_DEPTH) };
        const { assert!(SHELL_PREVIEW_BACKDROP_DEPTH < 0.00080) };
    }

    #[test]
    fn button_segment_sprites_keep_native_art_height() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [8.0, 30.0],
        };
        let segment = ButtonSegment {
            piece: ButtonPiece::Left,
            x: 635.0,
            width: 8.0,
            uv_x_ratio: 0.0,
            uv_width_ratio: 1.0,
        };

        assert_eq!(button_segment_sprite_size(entry, segment), [8.0, 30.0]);
    }

    fn assert_f32_close(left: f32, right: f32) {
        assert!((left - right).abs() < 0.00001, "{left} != {right}");
    }

    #[test]
    fn decoded_preview_surface_does_not_imply_start_marker_overlays() {
        let order =
            skirmish_shell_semantic_draw_order(&compute_layout(800, 600), false, true, false, 0);
        assert!(order.contains(&SkirmishShellDrawRole::PreviewSurface));
        assert!(!order.contains(&SkirmishShellDrawRole::StartMarker));
        assert!(!order.contains(&SkirmishShellDrawRole::StartMarkerLabel));
    }

    #[test]
    fn choose_map_modal_semantic_draw_order_replaces_parent_shell() {
        let layout = compute_layout(800, 600);
        let order = choose_map_modal_semantic_draw_order(&layout, true);

        assert_eq!(order[0], SkirmishShellDrawRole::RightPanelTopSdtp);
        assert_eq!(
            &order[1..10],
            [SkirmishShellDrawRole::RightPanelTileSdbtnbkgd; 9]
        );
        assert_eq!(order[10], SkirmishShellDrawRole::RightPanelBottomSdbtm);
        assert_eq!(order[11], SkirmishShellDrawRole::LowerSideLwscrnl);
        assert_eq!(
            order[12],
            SkirmishShellDrawRole::ChooseMapBackgroundCustomizeBattle800
        );
        assert!(!order.contains(&SkirmishShellDrawRole::ChooseMapModalBackdrop));
        assert_eq!(
            order[13],
            SkirmishShellDrawRole::RightPanelTopHighlightSdtpFrame1
        );
        assert!(!order.contains(&SkirmishShellDrawRole::RightPanelMapButtonSdmpbtn));
        assert!(!order.contains(&SkirmishShellDrawRole::RightPanelOverlaySdbtnanmFrame10));
        let first_listbox = order
            .iter()
            .position(|role| *role == SkirmishShellDrawRole::ChooseMapListbox)
            .expect("Choose Map listbox role");
        assert!(first_listbox > 13);
        assert_eq!(
            &order[first_listbox..first_listbox + 2],
            [SkirmishShellDrawRole::ChooseMapListbox; 2]
        );
        assert_eq!(
            &order[first_listbox + 2..first_listbox + 5],
            [SkirmishShellDrawRole::ChooseMapOwnerDrawButton; 3]
        );
        assert_eq!(
            order[first_listbox + 5],
            SkirmishShellDrawRole::ChooseMapPreviewStatic
        );
        assert!(!order.contains(&SkirmishShellDrawRole::ParentBackgroundMnscrnlLarge));
        assert!(!order.contains(&SkirmishShellDrawRole::OwnerDrawButton));

        let fallback = choose_map_modal_semantic_draw_order(&layout, false);
        assert_eq!(fallback[12], SkirmishShellDrawRole::ChooseMapModalBackdrop);
        assert!(!fallback.contains(&SkirmishShellDrawRole::ChooseMapBackgroundCustomizeBattle800));
    }

    #[test]
    fn random_map_setup_semantic_draw_order_uses_generic_shell_profile() {
        let layout = compute_layout(800, 600);
        let order = random_map_setup_semantic_draw_order(&layout, true);
        let background = order
            .iter()
            .position(|role| *role == SkirmishShellDrawRole::RandomMapBackgroundMnscrnlLarge)
            .expect("RMG MNSCRNL role");
        let highlight = order
            .iter()
            .position(|role| *role == SkirmishShellDrawRole::RightPanelTopHighlightSdtpFrame1)
            .expect("RMG SDTP frame-1 role");
        let first_control = order
            .iter()
            .position(|role| *role == SkirmishShellDrawRole::RandomMapOptionControl)
            .expect("RMG option-control role");

        assert_eq!(order[0], SkirmishShellDrawRole::RightPanelTopSdtp);
        assert_eq!(order[10], SkirmishShellDrawRole::RightPanelBottomSdbtm);
        assert_eq!(order[11], SkirmishShellDrawRole::LowerSideLwscrnl);
        assert!(background < highlight);
        assert!(highlight < first_control);
        assert!(!order.contains(&SkirmishShellDrawRole::RightPanelMapButtonSdmpbtn));
        assert!(!order.contains(&SkirmishShellDrawRole::RightPanelOverlaySdbtnanmFrame10));
        assert!(!order.contains(&SkirmishShellDrawRole::ChooseMapBackgroundCustomizeBattle800));

        let fallback = random_map_setup_semantic_draw_order(&layout, false);
        assert!(fallback.contains(&SkirmishShellDrawRole::RandomMapModalBackdrop));
        assert!(!fallback.contains(&SkirmishShellDrawRole::RandomMapBackgroundMnscrnlLarge));
    }

    #[test]
    fn validation_modal_semantic_draw_order_is_blocking_overlay() {
        let order = validation_modal_semantic_draw_order();

        assert_eq!(
            order,
            vec![
                SkirmishShellDrawRole::ValidationModal,
                SkirmishShellDrawRole::ValidationModalButton
            ]
        );
        assert!(!order.contains(&SkirmishShellDrawRole::OwnerDrawButton));
        assert!(!order.contains(&SkirmishShellDrawRole::ChooseMapOwnerDrawButton));
    }

    #[test]
    fn start_marker_instances_apply_verified_shape_offsets() {
        assert_eq!(
            start_marker_top_left(120, 70, crate::ui::shell::geom::RETAIL_SCALE),
            (111, 64)
        );
    }

    #[test]
    fn skirmish_dropdown_ownerdraw_source_colors_are_decoded_bbggrr() {
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[0],
            0xA7 as f32 / 255.0,
        );
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[1],
            0xBE as f32 / 255.0,
        );
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[2],
            0xC5 as f32 / 255.0,
        );
        assert_eq!(
            OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF,
            [1.0, 0.0, 0.0]
        );
    }
}
mod abort;
pub(crate) use abort::render_abort_shell;
mod diplomacy;
pub(crate) use diplomacy::render_diplomacy_shell;
mod restate;
pub(crate) use restate::render_restate_shell;
mod connection;
pub(crate) use connection::{connection_shell_drawable, render_connection_shell};

mod list;
pub(crate) use list::paint_list_frame;

mod sound;
pub(crate) use sound::render_sound_shell;

pub(crate) use chrome::type3_button_frames;
#[cfg(target_os = "android")]
pub(crate) use controls::push_new_edit;

mod keyboard;
mod lan_lobby;
mod shell_box;
pub(crate) use shell_box::{BoxLook, controller_tree, paint_shell_box};
mod wol_buddy;
mod wol_lobby;
mod wol_login;
mod wol_page;
mod wol_quick_match;
/// VERA's send key in `rect`, drawn with the online room's emote button art
/// (`0x3ED`'s released image, as `Picture::Emote` draws it).
fn push_chat_send_key(
    controls: &mut Vec<crate::render::batch::SpriteInstance>,
    atlas: &crate::render::skirmish_shell_chrome::SkirmishShellChromeAtlas,
    scale: crate::ui::shell::geom::ShellScale,
    rect: crate::ui::shell::geom::RectPx,
) {
    let (Some(mut entry), _) = atlas.wol_emote_images() else {
        return;
    };
    let [aw, ah] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    if aw <= 0.0 || ah <= 0.0 {
        return;
    }
    let draw = [aw.min(rect.w as f32), ah.min(rect.h as f32)];
    entry.uv_size[0] *= draw[0] / aw;
    entry.uv_size[1] *= draw[1] / ah;
    crate::render::shell_paint::push_entry_sized(
        controls,
        entry,
        rect.x as f32,
        rect.y as f32,
        draw,
        SHELL_CONTROL_DEPTH,
    );
}

pub(crate) use lan_lobby::render_lan_lobby;
pub(crate) use wol_buddy::paint_wol_buddy_children;
pub(crate) use wol_lobby::{
    WolLobbyPaint, paint_wol_card_countries, paint_wol_lobby_children, paint_wol_lobby_popup,
    paint_wol_player_card,
};
pub(crate) use wol_login::{paint_wol_account_form, paint_wol_login_children};
pub(crate) use wol_page::{
    paint_wol_add_buddy, paint_wol_page_dialog, paint_wol_page_received, paint_wol_verify,
    surrender_draw,
};
pub(crate) use wol_quick_match::paint_wol_quick_match_children;
mod coop_score;
mod multiplayer_setup;
pub(crate) use coop_score::render_coop_score;
pub(crate) use keyboard::render_keyboard_shell;
pub(crate) use multiplayer_setup::render_multiplayer_setup;
