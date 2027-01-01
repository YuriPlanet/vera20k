//! BC/BD/C2/C9 setup paint using the shared shell compositor and native widgets.
//! Session data is a read-only projection; rendering never changes readiness.

use super::chrome::*;
use super::controls::team_caption_tint;
use super::gui_paint::{
    ButtonArt, ComboArt, FrameArt, GuiStyle, Picture, paint_gui_ids, paint_gui_styled,
};
use super::in_game_shell::{
    self, InGameShellFrame, ShellFrameArt, ShellFrameCursor, ShellFrameOverlay,
};
use super::preview::{
    aspect_fit_rect, build_preview_surface_instance, ensure_map_preview_texture,
    ensure_zoom_texture, project_preview_start_positions, push_start_marker_sprites, zoom_draws,
};
use super::text::{push_start_marker_labels, static_label, status_line_label};
use super::{
    SHELL_CONTROL_DEPTH, SHELL_CONTROL_TEXT_DEPTH, SHELL_LABEL_TEXT_RGB, SHELL_LOWER_STRIP_DEPTH,
    SHELL_PARENT_BACKGROUND_DEPTH,
};
use crate::app::frontend::frontend_owners::{ScorePagesOwner, SkirmishAuxOwner};
use crate::app::frontend::online_owners::MultiplayerSetupOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::mods::Mods;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::{NetworkSetupProtocol, SetupViewContext};
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::map::preview::PreviewSourceBounds;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::hud_paint::Material;
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_text;
use crate::render::skirmish_shell_chrome::{SkirmishShellChromeAtlas, SkirmishShellChromeEntry};
use crate::skirmish_launch::LaunchStartPosition;
use crate::ui::multiplayer_setup::*;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::{RectPx, ShellAlign, ShellScale};
use crate::ui::shell::slide::ShellFrameWave;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::time::Instant;
use vera20k_gui::NodeId;

mod campaign;

pub fn render_multiplayer_setup(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    chrome: &ShellChromeOwner,
    scores: &ScorePagesOwner,
    skirmish_aux: &mut SkirmishAuxOwner,
    skirmish_shell_state: &SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    mods: &Mods,
    exit_wave: Option<&ShellFrameWave>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    cursor_ctx: crate::app::frontend::shell_cursor::ShellCursorContext,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let view = {
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol: protocol.as_ref(),
            multiplayer_setup: multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        crate::app::shell_network_setup::view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
    };
    let Some(view) = view else {
        crate::app::frontend::preview_zoom::close(&platform.window, skirmish_aux, dialogs);
        return Ok(());
    };
    crate::app::input::multiplayer_setup::update_geometry(
        renderer,
        shell_art,
        wol,
        wol_lobby_globals,
        protocol.as_ref(),
        multiplayer_setup,
        multiplayer_shell_runtime,
        skirmish_shell_state,
        dialogs,
        shell_layout,
        maps,
        session,
        session_mode,
        rules,
        process_assets,
        strings,
    );
    crate::app::shell_network_setup::verify_sync(
        &renderer.gpu,
        wol,
        protocol,
        shell_layout,
        session,
        session_mode,
    );
    let now = crate::util::time::Instant::now();
    let expanded = multiplayer_setup
        .as_ref()
        .is_some_and(|ui| ui.chat_log_expanded);
    let progress = multiplayer_setup
        .as_ref()
        .map(|ui| ui.chat_log_expansion_progress(now))
        .unwrap_or(if expanded { 1.0 } else { 0.0 });
    let layout = crate::app::input::multiplayer_setup::layout_of_with_chat_progress(
        &renderer.gpu,
        &view,
        expanded,
        progress,
    )
    .with_touch_send(platform.touch_send());
    let scale = layout.page.scale;
    let screen_size = renderer.window_chrome_size(chrome.screen());
    let (width, height) = screen_size;
    // The notice on its widgets before it paints.
    let notice_parts = (multiplayer_setup.as_ref())
        .and_then(|ui| ui.notice.as_ref())
        .map(|notice| super::shell_box::skirmish_parts(notice, (width as i32, height as i32)));
    {
        let notice = multiplayer_setup
            .as_ref()
            .and_then(|ui| ui.notice.as_ref());
        if let (Some(notice), Some(parts)) = (notice, notice_parts.as_ref()) {
            let controller = &mut *dialogs;
            if let Some(root) = controller.root_in(notice.dialog) {
                notice.sync(controller.gui_mut(), root, parts);
            }
        }
    }
    let now = Instant::now();
    let exit = exit_wave.cloned();
    let leaving = exit.is_some();
    let wave = exit.or_else(|| chrome.first_paint_slide().cloned());
    let sliding = wave.is_some();
    if view.campaign && view.dialog.wol() {
        shell_art.clear_map_preview();
    } else if let Some(index) = view.selected_map_index {
        ensure_map_preview_texture(
            platform,
            config,
            renderer,
            shell_art,
            chrome.screen(),
            multiplayer_shell_runtime,
            mods,
            maps,
            process_assets,
            settings,
            index,
            layout.map_preview,
        );
    } else if !view.dialog.host {
        let received = protocol
            .as_ref()
            .and_then(|protocol| protocol.received_preview());
        super::preview::ensure_received_preview_texture(renderer, shell_art, received);
    } else {
        shell_art.clear_map_preview();
    }
    let zoom_layout = ensure_zoom_texture(
        platform,
        config,
        renderer,
        shell_art,
        chrome.screen(),
        skirmish_aux,
        dialogs,
        maps,
        input,
        process_assets,
        strings,
        scale,
        !sliding,
    );
    let heading = strings.label(view.page().title_key, view.page().title_key);
    let accept_highlight = multiplayer_setup
        .as_mut()
        .expect("active setup")
        .accept_highlight(view.enabled(ACCEPT) && view.start_requested, now);
    let controller = &mut *dialogs;
    if let Some(node) = controller.control(view.page().dialog, ACCEPT) {
        let lit = vera20k_gui::Value::Bool(accept_highlight);
        let _ = controller
            .gui_mut()
            .set(node, vera20k_gui::Prop::Toggled, lit);
    }
    let labels = {
        let ui = multiplayer_setup.as_mut().expect("active setup");
        if !sliding && !ui.shown {
            ui.statics
                .show(&heading, &view.mode_label, &view.map_label, now);
            ui.shown = true;
        }
        ui.statics
            .set_map_labels(&view.mode_label, &view.map_label, now);
        let shown = ui.statics.paint(now, sliding);
        [
            (shown.heading, layout.page.title, ShellAlign::PANEL_TITLE),
            (
                shown
                    .game_type
                    .filter(|_| view.combo(CAMPAIGN_SERIES).is_none()),
                layout.mode_label,
                ShellAlign::H_CENTER,
            ),
            (
                shown
                    .map_label
                    .filter(|_| view.combo(CAMPAIGN_STAGE).is_none()),
                layout.map_label,
                ShellAlign::H_CENTER,
            ),
        ]
        .into_iter()
        .filter_map(|(shown, rect, align)| shown.map(|shown| static_label(shown, rect, align)))
        .chain(status_line_label(
            shown.status_line,
            layout.page.status_help,
        ))
        .collect::<Vec<_>>()
    };
    let look = crate::app::input::multiplayer_setup::room_look(
        multiplayer_setup.as_ref(),
        dialogs,
        input,
        &view,
    );
    let ui = multiplayer_setup.as_ref().expect("active setup");
    let atlas = shell_art.skirmish_chrome().expect("setup art");
    let font = &renderer.bit_font;
    let chrome_layout = crate::ui::skirmish_shell::compute_layout_on(scale, width, height);
    // VERA's room with the other wide menus shows the player's picture in
    // place of its stretched background.
    let pictured = shell_layout.wide()
        && layout.roster
        && scale.dialog_rect().x > 0
        && (atlas.wide_pictures)
            .get(&renderer.gpu, &renderer.batch_renderer, WidePage::Skirmish)
            .is_some();
    let mut art = if pictured {
        let mut art = super::launcher_options::wide_panel_instances(atlas, &chrome_layout);
        if !leaving {
            super::modals::push_wide_shades(&mut art, atlas, &[layout.wide_ground()]);
        }
        art
    } else {
        super::launcher_options::launcher_background_instances(atlas, width, height, scale)
    };
    // LAN 0xBB/BC/BD and WOL C2/C9 follow the persisted shell style, like
    // offline Skirmish: 72CF40's Cooperative setup art under Original YR Style,
    // the RA2 MNSCRN pair by default.
    let background_width = if scale.is_unscaled() { width } else { 800 };
    if let Some(background) = atlas
        .lan_background(view.page().dialog.0, background_width)
        .filter(|_| !pictured)
    {
        if scale.is_unscaled() {
            push_entry_native(
                &mut art,
                background,
                0,
                0,
                SHELL_PARENT_BACKGROUND_DEPTH - 0.000001,
            );
        } else {
            let origin = scale.dialog_rect();
            push_entry_grown(
                &mut art,
                background,
                origin.x,
                origin.y,
                scale,
                SHELL_PARENT_BACKGROUND_DEPTH - 0.000001,
            );
        }
    }
    // BC/BD share 102's D5/D6 = 1/1 chrome (6228E4..62298A).
    // Parent paint622130/622145 adds SDTP frame1 (72E8C0) and SDMPBTN
    // frame0 (72E860); slide6071E0 temporarily owns those panel draws.
    if layout.roster && !pictured {
        push_room_spread(
            &mut art,
            atlas,
            atlas
                .lan_background(view.page().dialog.0, 800)
                .or(atlas.generic_background_large_mnscrnl_shell),
            &chrome_layout,
        );
    }
    if let Some(wave) = &wave {
        push_slide_panel_art(&mut art, atlas, &chrome_layout, &wave.panel_art());
        push_slide_column(
            &mut art,
            atlas,
            &chrome_layout,
            &wave.button_draws(),
            SHELL_CONTROL_DEPTH,
        );
    } else {
        push_steady_optional_chrome_instances(
            &mut art,
            atlas,
            &chrome_layout,
            super::draw_order::ShellDialogChromeProfile::SkirmishSetup0x102,
        );
    }
    let mut controls = Vec::new();
    let mut texts = Vec::new();
    let mut overlay = ShellFrameOverlay {
        smooth_art: settings.draws_smooth_online_menus(shell_layout.native_controls()),
        wide_background: pictured
            .then(|| super::launcher_options::wide_background(WidePage::Skirmish, &chrome_layout)),
        ..Default::default()
    };
    let sized =
        |value: &str, rect: RectPx, align: ShellAlign, rgb: [f32; 3], depth: f32, size: f32| {
            shell_text::draw_in_rect_scaled(
                font,
                value,
                shell_text::TextRect::of(rect),
                rgb,
                align,
                [0.0; 2],
                depth,
                scale.factor() * size,
            )
        };
    // VERA's roster is smaller text than the shell's own, and its room's
    // text is green.
    let roster_size = if layout.roster {
        ROSTER_TEXT_SCALE
    } else {
        1.0
    };
    let label_rgb = if layout.roster {
        ROOM_TEXT_RGB
    } else {
        SHELL_LABEL_TEXT_RGB
    };
    // The room's widgets paint from its trees, in the order the room drew.
    let controller = &*dialogs;
    let page_root = controller.root_in(view.page().dialog);
    let text_of = |id: i32| widget_text(skirmish_shell_state, strings, &view, &layout, id);
    // VERA's guest Accept stays pressed while it reads Ready.
    let ready_pressed = crate::ui::multiplayer_setup::accept_button(&view)
        .is_some_and(|(_, pressed)| pressed);
    let accept_pressed =
        |id: i32| (ready_pressed && id == i32::from(ACCEPT)).then_some(true);
    let room_style = GuiStyle {
        buttons: ButtonArt::Modal,
        text_of: Some(&text_of),
        ..GuiStyle::default()
    };
    // The room's own looks: its texts' and cells' colours, its boxes and
    // bands, and its pictures.
    let drag = row_drag(controller, &view);
    let rgb_of = |id: i32| room_rgb(rules, &view, &look, id);
    let frame_of = |id: i32| room_frame(&view, &look, drag, id);
    let picture_of = |id: i32| room_picture(&view, id);
    let frames = GuiStyle {
        frame_of: Some(&frame_of),
        ..room_style
    };
    let paint_ids = |root: Option<NodeId>, ids: &[u16], scale, style| {
        root.map(|root| {
            paint_gui_ids(
                &platform.ime,
                &renderer.bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                controller.gui(),
                root,
                ids.iter().copied(),
                scale,
                style,
            )
        })
        .unwrap_or_default()
    };
    // The room's own nodes, found when its page was built.
    let nodes = Some(ui.room_nodes.get())
        .filter(|nodes| page_root.is_some() && nodes.root == page_root)
        .unwrap_or_default();
    let paint_node = |node: Option<NodeId>, style| {
        node.map(|node| {
            paint_gui_styled(
                &platform.ime,
                &renderer.bit_font,
                shell_art,
                dialogs,
                rules,
                strings,
                controller.gui(),
                node,
                scale,
                &[],
                style,
            )
        })
        .unwrap_or_default()
    };
    // The column labels and the roster's headers in the room's text, at
    // the roster's size over VERA's roster.
    let room_text = GuiStyle {
        text_factor: Some(scale.factor() * roster_size),
        rgb: label_rgb,
        rgb_of: Some(&rgb_of),
        ..room_style
    };
    if !leaving && ui.notice.is_none() {
        if let Some(panels) = layout.campaign {
            campaign::paint(
                &mut controls,
                &mut texts,
                atlas,
                font,
                &layout,
                panels,
                &view,
                protocol.as_ref(),
                session,
                strings,
            );
        }
        let statics = paint_node(
            nodes.labels,
            GuiStyle {
                fit_text: true,
                ..room_text
            },
        );
        texts.extend(statics.texts);
        if view.pages.len() > 1 {
            // Ordinary MNBTTN buttons, as Game Options' OK; one with no page
            // to go to is hidden. The line between them names the page.
            let ids = [PREVIOUS_ROWS, NEXT_ROWS];
            let buttons = paint_ids(page_root, &ids, scale, room_style);
            controls.extend(buttons.lane(Material::Controls).copied());
            texts.extend(buttons.texts);
            texts.extend(paint_node(nodes.page_line, room_style).texts);
        }
        // VERA's roster's headers: the caption where the players' names
        // stand, then Join (or Watch), text at the column's right end like
        // its cells, lit with its group's box under the pointer and grey
        // while it is closed; and a box around each group, lit while a press
        // in it joins the group or the host carries a row over it.
        if layout.roster {
            let headers = paint_node(nodes.headers, room_text);
            texts.extend(headers.texts);
            // Each group's Join (or Watch) is a small MNBTTN button at its
            // header's right end, the whole button the click target: its
            // caption yellow, white under the pointer or press, dim while it
            // does nothing now.
            for row in 0..MODERN_SETUP_ROWS {
                let Some(header) = view.headers[row]
                    .as_ref()
                    .filter(|header| header.join.is_some())
                else {
                    continue;
                };
                let join = team_join(row);
                let lit = look.pressed(join) || look.target == Some(join);
                let style = GuiStyle {
                    buttons: ButtonArt::ModalSliced,
                    grey_disabled_sliced_buttons: true,
                    rgb: if !header.join_enabled {
                        ROOM_CLOSED_TEXT_RGB
                    } else if lit {
                        [1.0, 1.0, 1.0]
                    } else {
                        ROOM_TEXT_RGB
                    },
                    ..room_style
                };
                let button = paint_ids(page_root, &[join], scale, style);
                controls.extend(button.lane(Material::Controls).copied());
                texts.extend(button.texts);
            }
            // A box shows round each group with a header.
            let boxes = paint_node(nodes.boxes, frames);
            controls.extend(boxes.lane(Material::Controls).copied());
            // The carried row's name follows the pointer, centred on it.
            if let Some(drag) = drag.filter(|drag| drag.carrying)
                && let Some(name) = view
                    .combos
                    .iter()
                    .find(|combo| {
                        combo.row == drag.row
                            && matches!(
                                SetupColumn::decode(combo.id),
                                Some((SetupColumn::Player, _))
                            )
                    })
                    .and_then(|combo| combo.choices.get(combo.selected?))
            {
                let (x, y) = drag.at;
                let h = (ROSTER_LINE_H * scale.factor()).round() as i32;
                texts.push(sized(
                    &name.text,
                    RectPx::new(x - 10 * h, y - h / 2, 20 * h, h),
                    ShellAlign::H_CENTER | ShellAlign::V_CENTER,
                    ROOM_TEXT_RGB,
                    SHELL_CONTROL_TEXT_DEPTH,
                    ROSTER_TEXT_SCALE,
                ));
            }
            // The shell's own scrollbar, when the groups do not all fit.
            let bar = paint_node(nodes.scroll, frames);
            controls.extend(bar.lane(Material::Controls).copied());
        }
        // VERA's team bar under the roster, in its own box: the Teams count
        // and the host's Room size (drawn with the room's trackbars), and the
        // host's two lists (drawn with the room's combos).
        let team_bar = GuiStyle {
            text_factor: Some(scale.factor() * ROSTER_TEXT_SCALE),
            ..frames
        };
        let team_bar = paint_node(nodes.team_bar, team_bar);
        controls.extend(team_bar.lane(Material::Controls).copied());
        texts.extend(team_bar.texts);
        // VERA's roster marks the local player's row with a dark band.
        if layout.roster {
            let bands = paint_node(nodes.bands, frames);
            controls.extend(bands.lane(Material::Controls).copied());
        }
        // The rows' lists, VERA's roster's as its cells; the team bar's and a
        // campaign's lists on faces. An open list goes over the page in the
        // room's text, a grey item (one a team bar list cannot have now) in
        // the disabled colour.
        let shown: Vec<&SetupCombo> = view.combos.iter().filter(|combo| combo.visible).collect();
        let faced = |id: u16| {
            view.combo(id)
                .is_some_and(|combo| !layout.roster || roster_cell_faced(&view, combo))
        };
        let team_bar = |id: u16| layout.roster && matches!(id, TEAM_MENU | SEAT_MENU);
        let rows_of = |id: i32| {
            let combo = view.combo(u16::try_from(id).ok()?)?;
            let row = |choice: &SetupChoice| {
                let text = choice
                    .swatch
                    .map_or_else(|| choice.text.clone(), |_| String::new());
                (text, if choice.greyed { 0x0000_009F } else { u32::MAX })
            };
            Some(combo.choices.iter().map(row).collect())
        };
        let centred_roster_face = |raw_id: i32| {
            let Some(id) = u16::try_from(raw_id).ok() else {
                return false;
            };
            let Some((column, _)) = SetupColumn::decode(id) else {
                return false;
            };
            let Some(choice) = view
                .combo(id)
                .and_then(|combo| combo.selected.and_then(|row| combo.choices.get(row)))
            else {
                return false;
            };
            matches!(column, SetupColumn::Start | SetupColumn::Team)
                || roster_random_marker(column, choice)
        };
        // VERA's roster's cells show only their value or swatch.
        let combo_style = GuiStyle {
            combos: match layout.roster {
                true => ComboArt::Cell,
                false => ComboArt::Plain,
            },
            rows_of: Some(&rows_of),
            rgb_of: Some(&rgb_of),
            text_rgb_of: Some(&rgb_of),
            text_factor: layout.roster.then(|| scale.factor() * ROSTER_TEXT_SCALE),
            rgb: label_rgb,
            ..room_style
        };
        let ids = |pick: &dyn Fn(u16) -> bool| -> Vec<u16> {
            shown
                .iter()
                .map(|combo| combo.id)
                .filter(|id| pick(*id))
                .collect()
        };
        // The team bar's and a campaign's lists on the shell's faces, their
        // pick in the face colour (yellow, the team bar's at the roster's
        // size), their open lists in the room's text at the roster's size.
        let face_style = GuiStyle {
            combos: ComboArt::Plain,
            slice_face: true,
            centred_faces: Some(&centred_roster_face),
            ..combo_style
        };
        let colour = |id: u16| matches!(SetupColumn::decode(id), Some((SetupColumn::Color, _)));
        for (ids, style) in [
            (ids(&|id| !faced(id)), combo_style),
            (
                ids(&team_bar),
                GuiStyle {
                    face_factor: Some(scale.factor() * ROSTER_TEXT_SCALE),
                    ..face_style
                },
            ),
            (
                ids(&|id| faced(id) && !team_bar(id) && colour(id)),
                GuiStyle {
                    square_swatch: false,
                    ..face_style
                },
            ),
            (
                ids(&|id| faced(id) && !team_bar(id) && !colour(id)),
                face_style,
            ),
        ] {
            let combos = paint_ids(page_root, &ids, scale, style);
            controls.extend(combos.lane(Material::Controls).copied());
            overlay
                .controls
                .extend(combos.lane(Material::Popup).copied());
            texts.extend(combos.texts);
            overlay.texts.extend(combos.popup_texts);
        }
        // The rows' pictures: VERA's roster names the side in text and
        // shows no flags or acceptance; a player's badge stands in front of
        // the name, shrunk to fit.
        let pictures = GuiStyle {
            picture_of: Some(&picture_of),
            ..room_style
        };
        let icons = paint_node(nodes.icons, pictures);
        controls.extend(icons.lane(Material::Controls).copied());
        // VERA's room keeps its options in Game Options; Difficulty stays.
        if layout.game_options.is_none() {
            let options = paint_ids(page_root, &option_ids(&view, &layout), scale, room_style);
            controls.extend(options.lane(Material::Controls).copied());
            texts.extend(options.texts);
        }
        // The team bar's trackbars draw at its 78% and keep their values at
        // the roster's text size.
        for bar in view.trackbars.iter().filter(|bar| {
            bar.visible
                && !OPTION_TRACKBARS.contains(&bar.id)
                && !matches!(bar.id, SUPERWEAPON_LIMIT | TECH_LEVEL)
        }) {
            let bar_scale = layout.control_scale(bar.id);
            let text_factor = (bar_scale != scale).then(|| scale.factor() * ROSTER_TEXT_SCALE);
            let style = GuiStyle {
                text_factor,
                ..room_style
            };
            let bar = paint_ids(page_root, &[bar.id], bar_scale, style);
            controls.extend(bar.lane(Material::Controls).copied());
            texts.extend(bar.texts);
        }
        // The host's Auto-ready checkbox on the team bar, greyed: it is
        // always on for now. Its label at the roster's text size.
        if layout.auto_ready.is_some() {
            let style = GuiStyle {
                text_factor: Some(scale.factor() * ROSTER_TEXT_SCALE),
                ..room_style
            };
            let check = paint_ids(page_root, &[AUTO_READY], scale, style);
            controls.extend(check.lane(Material::Controls).copied());
            texts.extend(check.texts);
        }
        // A cooperative map's description and Difficulty's words.
        let notes = paint_node(nodes.notes, room_style);
        texts.extend(notes.texts);
        // The chat edit as its widget holds it: it keeps the room's focus,
        // and its caret, under the room's boxes too.
        let dialog = view.page().dialog;
        let chat_focus = |_: NodeId| controller.focused_control(dialog) == Some(CHAT);
        let chat_caret = |node: NodeId| controller.caret_visible_in(dialog, node);
        let chat_edit = GuiStyle {
            focus_of: Some(&chat_focus),
            caret_of: Some(&chat_caret),
            // A whole authored pixel scales to two device pixels at 1.8x,
            // but the reference leaves a one-device-pixel-wide frame
            // adjustment beyond the 1.2x layout.
            edit_frame_right_px: (scale.factor() - 1.2).max(0.0).round() as i32,
            #[cfg(not(any(target_os = "android", target_os = "horizon")))]
            ime_target: Some(crate::app::types::ImeTarget::SetupChat),
            #[cfg(any(target_os = "android", target_os = "horizon"))]
            ime_target: Some(crate::app::types::ImeTarget::Gui),
            rgb: label_rgb,
            ..GuiStyle::default()
        };
        let chat = paint_node(nodes.chat, chat_edit);
        controls.extend(chat.lane(Material::Controls).copied());
        texts.extend(chat.texts);
        let ai=paint_ids(page_root,&LAN_AI_CONTROLS,scale,
            GuiStyle {buttons: ButtonArt::ModalSliced, ..room_style});
        controls.extend(ai.lane(Material::Controls).copied());
        texts.extend(ai.texts);
        let chat_rows = |_| {
            let line = |line: &crate::ui::lan_shell::LanChatLine| {
                (String::from_utf16_lossy(&line.text), line.color)
            };
            Some(ui.chat.lines.iter().map(line).collect())
        };
        let chat_style = GuiStyle {
            rows_of: Some(&chat_rows),
            solid_lists: false,
            text_factor: Some(scale.factor() * layout.chat_text_scale()),
            rgb: label_rgb,
            ..GuiStyle::default()
        };
        if layout.chat_log.h > 0 {
            if layout.chat_log_expanded() {
                // Text is composited after control sprites, so the shade
                // cannot darken roster labels underneath it: darken their
                // glyphs under the panel as the shade would. The chat's own
                // rows are appended after and stay bright.
                shade_texts_under(&mut texts, layout.chat_log, CHAT_DRAWER_SHADE);
            }
            if let Some(pixel) = atlas.white_pixel {
                controls.push(crate::render::shell_paint::wide_shade(
                    pixel,
                    layout.chat_log,
                    CHAT_DRAWER_SHADE,
                    SHELL_CONTROL_DEPTH + 0.00001,
                ));
            }
            let chat = paint_ids(page_root, &[CHAT_LOG], scale, chat_style);
            controls.extend(chat.lane(Material::Controls).copied());
            texts.extend(chat.texts);
        }
        if !sliding {
            if view.dialog.wol()
                && let Some(room) = session.campaign_room()
                && let Some(side) = crate::app::shell_network_setup::campaign_room::emblem(
                    process_assets,
                    room.series(),
                )
                && let Some(Some(emblem)) = atlas.campaign_emblems.get(side.slot())
            {
                push_entry_fitted(
                    &mut controls,
                    *emblem,
                    layout.map_preview,
                    scale,
                    SHELL_CONTROL_DEPTH,
                );
            }
            if let Some(preview) = shell_art.map_preview() {
                let picture = preview.size();
                overlay.preview =
                    build_preview_surface_instance(layout.map_preview, picture.0, picture.1);
                // A received preview's markers are the host's 'W' pairs over
                // its bounds, drawn when 1 <= count <= 8 (0x00640710).
                let received_bounds = preview
                    .is_received()
                    .then(|| {
                        multiplayer_shell_runtime
                            .start_staging()
                            .preview_source_bounds()
                    })
                    .flatten();
                // The host's RandMap sentinel numbers the last Generate's
                // starts, copied back by 0x0058BB30 (0x005E67ED).
                let entry = view
                    .selected_map_index
                    .and_then(|index| maps.catalog().shell_maps().get(index));
                let own_bounds = super::preview::start_marker_bounds(
                    entry
                        .is_some_and(super::preview::is_random_map_sentinel_entry)
                        .then(|| skirmish_aux.random_map_retention().generated_header()),
                    entry.and_then(|entry| entry.preview_source_bounds.as_ref()),
                );
                let bounds = protocol
                    .as_ref()
                    .and_then(|protocol| protocol.received_preview_bounds())
                    .or(received_bounds.as_ref())
                    .or(own_bounds.as_ref());
                overlay.zoom = zoom_layout.as_ref().map(|zoom_layout| {
                    zoom_draws(
                        renderer,
                        chrome.screen(),
                        atlas,
                        zoom_layout,
                        bounds,
                        scale,
                    )
                });
                if let Some(bounds) = bounds {
                    let (positions, labels) = room_preview_starts(
                        bounds,
                        layout.map_preview,
                        picture,
                        screen_size,
                        scale,
                        &renderer.bit_font,
                    );
                    push_start_marker_sprites(&mut controls, atlas, &positions, scale, 0.00056);
                    texts.push(labels);
                }
            }
            let ids: Vec<u16> = view.page().buttons().map(|button| button.id).collect();
            let style = GuiStyle {
                buttons: super::gui_paint::ButtonArt::Panel,
                pressed_of: Some(&accept_pressed),
                ..room_style
            };
            let buttons = paint_ids(page_root, &ids, scale, style);
            art.extend(buttons.lane(Material::Controls).copied());
            texts.extend(buttons.texts);
        }
        // C2/C9 0x3ED image button (00612B70, frame type 0): +0x14 wodact
        // released, +0x18 wouact while pressed, copied 1:1 at the rect's
        // top-left with no frame or caption (0x6131D7..0x613237).
        let emote_pressed = |id: i32| (id == i32::from(EMOTE)).then(|| look.pressed(EMOTE));
        let emote = GuiStyle {
            buttons: ButtonArt::Image,
            picture_of: Some(&picture_of),
            pressed_of: Some(&emote_pressed),
            ..GuiStyle::default()
        };
        let emote = paint_node(nodes.emote, emote);
        controls.extend(emote.lane(Material::Controls).copied());
        texts.extend(crate::render::shell_paint::paint_labels_scaled(
            font,
            &labels,
            scale.factor(),
        ));
        // VERA's Game Options over the room, on the box art the online
        // lobby's popups use: the box and its OK first, then its controls.
        if ui.game_options
            && let Some(popup) = layout.game_options
        {
            overlay
                .controls
                .extend(super::wol_lobby::online_box(atlas, popup.dialog, scale));
            let ids: Vec<u16> = [GAME_OPTIONS_OK]
                .into_iter()
                .chain(option_ids(&view, &layout))
                .collect();
            let style = GuiStyle {
                text_of: Some(&text_of),
                ..GuiStyle::popup()
            };
            let widgets = paint_ids(controller.root_in(GAME_OPTIONS_BOX), &ids, scale, style);
            overlay
                .controls
                .extend(widgets.lane(Material::Controls).copied());
            overlay.texts.extend(widgets.texts);
        }
        // VERA asks a guest before downloading a map it does not have, then
        // shows the download, on the art of VERA's other online-service boxes.
        if let Some(offer) = ui.map_offer.as_ref() {
            let boxed = &layout.map_offer;
            let progress = offer
                .downloading
                .then(|| {
                    protocol
                        .as_ref()
                        .and_then(|protocol| protocol.transfer_progress())
                })
                .flatten()
                .map(|(completed, total)| (u64::from(completed), u64::from(total)));
            let body = match progress {
                Some((completed, total)) => crate::i18n::tr_fill(
                    "VERA:DownloadingMapPercent",
                    &[
                        ("name", &offer.name),
                        ("percent", &(completed.min(total) * 100 / total.max(1))),
                    ],
                ),
                None if offer.downloading => {
                    crate::i18n::tr_fill("VERA:DownloadingMap", &[("name", &offer.name)])
                }
                None => offer.message.clone(),
            };
            overlay.controls.extend(super::wol_lobby::online_box(
                atlas,
                boxed.dialog,
                crate::ui::shell::geom::RETAIL_SCALE,
            ));
            let text_of = |id: i32| match u16::try_from(id).ok()? {
                MAP_OFFER_BODY => Some(body.clone()),
                MAP_OFFER_DOWNLOAD => Some(crate::i18n::tr(offer.button_key)),
                MAP_OFFER_LEAVE => Some(strings.label("GUI:Leave", "Leave")),
                _ => None,
            };
            // Download greys while the map comes, but still takes a press.
            let enabled_of =
                |id: i32| (id == i32::from(MAP_OFFER_DOWNLOAD)).then_some(!offer.downloading);
            // How much of the map has arrived, in the label colour.
            let frame_of = |id: i32| {
                let (done, total) = progress.filter(|_| id == i32::from(MAP_OFFER_PROGRESS))?;
                Some(FrameArt::Progress {
                    rgb: SHELL_LABEL_TEXT_RGB,
                    done,
                    total,
                    depth: super::wol_lobby::POPUP_DEPTHS.button,
                })
            };
            let style = GuiStyle {
                text_of: Some(&text_of),
                enabled_of: Some(&enabled_of),
                frame_of: Some(&frame_of),
                ..GuiStyle::popup()
            };
            // Its text, buttons and bar in tree order.
            let scale = crate::ui::shell::geom::RETAIL_SCALE;
            let widgets = controller
                .root_in(MAP_OFFER_BOX)
                .map(|root| {
                    paint_gui_styled(
                        &platform.ime,
                        &renderer.bit_font,
                        shell_art,
                        dialogs,
                        rules,
                        strings,
                        controller.gui(),
                        root,
                        scale,
                        &[],
                        style,
                    )
                })
                .unwrap_or_default();
            overlay
                .controls
                .extend(widgets.lane(Material::Controls).copied());
            overlay.texts.extend(widgets.texts);
        }
    }
    if let (Some(notice), Some(parts)) = (&ui.notice, notice_parts.as_ref()) {
        // 5D3514 replaces the parent dialog with the shared empty shell
        // backdrop, centred under the box as on every other page, VERA's
        // room's too.
        art.clear();
        super::modals::push_message_box_backdrop_instances(
            &mut art,
            atlas,
            &crate::ui::skirmish_shell::compute_layout_on(scale.centred(), width, height),
        );
        let ok = look.notice_ok;
        let pressed = |id| ok && id == crate::ui::shell::modal::control::OK;
        let box_look = super::BoxLook::skirmish(atlas.mode_two_dialog_background(None));
        let (sprites, texts) = (&mut overlay.controls, (&mut overlay.texts, false));
        let tree = super::controller_tree(dialogs, notice.dialog);
        super::shell_box::push_skirmish_box(
            &platform.ime,
            &renderer.bit_font,
            shell_art,
            dialogs,
            rules,
            strings,
            Some(atlas),
            tree,
            notice,
            parts,
            pressed,
            box_look,
            sprites,
            texts,
        );
    }
    // The page dialog 0xCF over C2/C9 (0x0077D820 keeps the page painting).
    if let Some((_, page)) = crate::app::frontend::wol_welcome_render::page_dialogs_paint(
        &platform.ime,
        renderer,
        shell_art,
        wol,
        None,
        dialogs,
        rules,
        strings,
    ) {
        overlay.controls.extend(page.controls);
        overlay.texts.extend(page.texts);
    }
    // Start Game Now's 0x130 over the locked C2/C9; VERA's room waits a
    // moment so a quick check does not flash it.
    let verify = crate::app::shell_network_setup::verify(protocol.as_ref());
    if verify.is_some_and(|verify| !verify.shown(view.dialog.modern, now)) {
        platform.window.request_redraw();
    }
    if let Some(verify) = verify.filter(|verify| verify.shown(view.dialog.modern, now)) {
        let paint = super::paint_wol_verify(
            &platform.ime,
            renderer,
            shell_art,
            None,
            dialogs,
            rules,
            strings,
            verify,
            &crate::app::shell_network_setup::verify_layout(
                &renderer.gpu,
                wol,
                protocol.as_ref(),
                shell_layout,
                session,
                session_mode,
            ),
        );
        overlay.controls.extend(paint.controls);
        overlay.texts.extend(paint.texts);
    }
    // VERA's send key beside the chat box. Only the LAN room needs it: the
    // online room already has its native emote button in the chat row
    // (`0x3ED`, WOL rooms only). It goes with the page's slide, like the LAN
    // lobby's.
    if !leaving && let Some(rect) = layout.chat_send(view.dialog) {
        super::push_chat_send_key(&mut overlay.controls, atlas, scale, rect);
    }
    in_game_shell::render_shell_frame(
        platform,
        renderer,
        shell_art,
        chrome.screen(),
        scores.campaign_score_art(),
        shell_layout,
        sim_runtime,
        input,
        match_presentation,
        menus,
        rules,
        settings,
        encoder,
        destination,
        InGameShellFrame {
            art,
            controls,
            texts,
            label: match view.page().dialog.0 {
                0xBC => "LAN Host BC",
                0xBD => "LAN Guest BD",
                0xC2 => "WOL Host C2",
                _ => "WOL Guest C9",
            },
        },
        ShellFrameArt::Launcher,
        overlay,
        ShellFrameCursor::Visible(cursor_ctx),
    )?;
    platform.window.request_redraw();
    Ok(())
}

/// VERA's room on a window wider than the shell, which stands at its right
/// edge: the background's art left of the right panel and the lower strip,
/// stretched across from the window's left edge, under the room's columns.
fn push_room_spread(
    art: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    background: Option<SkirmishShellChromeEntry>,
    chrome: &crate::ui::skirmish_shell::SkirmishShellLayout,
) {
    let dialog = chrome.scale.dialog_rect();
    if dialog.x <= 0 || dialog.w <= 0 {
        return;
    }
    let panel_x = chrome.right_panel.top.x;
    if let Some(background) = background {
        // The frame down the art's left edge keeps its own width, and the
        // art from there to the panel stretches over the rest.
        let art_w = background.pixel_size[0].max(1.0);
        let frame_w = ROOM_FRAME_W as f32 * chrome.scale.factor();
        let mut frame = background;
        frame.uv_size[0] *= ROOM_FRAME_W as f32 / art_w;
        let mut rest = background;
        rest.uv_origin[0] += frame.uv_size[0];
        rest.uv_size[0] = background.uv_size[0] * (panel_x - dialog.x) as f32 / dialog.w as f32
            - frame.uv_size[0];
        for (entry, x, w) in [
            (frame, 0.0, frame_w),
            (rest, frame_w, panel_x as f32 - frame_w),
        ] {
            push_entry_sized(
                art,
                entry,
                x,
                dialog.y as f32,
                [w, dialog.h as f32],
                SHELL_PARENT_BACKGROUND_DEPTH - 0.000002,
            );
        }
    }
    if let Some(strip) = lower_strip_entry(atlas, chrome) {
        let rect = lower_strip_rect(chrome, strip);
        push_entry_sized(
            art,
            strip,
            0.0,
            rect.y as f32,
            [(rect.x + rect.w) as f32, rect.h as f32],
            SHELL_LOWER_STRIP_DEPTH - 0.000001,
        );
    }
}

/// BC/BD/C2/C9 draw the starts over the fitted preview in destination coordinates.
fn room_preview_starts(
    bounds: &PreviewSourceBounds,
    preview_box: RectPx,
    picture: (u32, u32),
    destination: (u32, u32),
    scale: ShellScale,
    font: &BitFont,
) -> (Vec<(i32, i32)>, shell_text::ShellTextDraw) {
    let fitted = aspect_fit_rect(preview_box, picture.0, picture.1);
    let positions = project_preview_start_positions(bounds, fitted);
    let mut instances = Vec::new();
    push_start_marker_labels(&mut instances, font, &positions, scale, 0.00040);
    let labels = shell_text::ShellTextDraw {
        instances,
        // DrawStartPositions640710 clips the digits to the destination surface.
        scissor: shell_text::ScissorRect {
            x: 0,
            y: 0,
            w: destination.0,
            h: destination.1,
        },
    };
    (positions, labels)
}

/// A roster row's height in 800x600 pixels, for the name a drag carries.
const ROSTER_LINE_H: f32 = 20.0;

/// VERA: how dark the open chat drawer's backing is over the roster; the
/// roster still shows faintly through it.
const CHAT_DRAWER_SHADE: f32 = 0.82;

/// Darkens the glyphs of `texts` whose centre lies under `panel` (screen
/// pixels) as a black shade of opacity `shade` drawn over them would.
fn shade_texts_under(texts: &mut [shell_text::ShellTextDraw], panel: RectPx, shade: f32) {
    let keep = 1.0 - shade.clamp(0.0, 1.0);
    for glyph in texts.iter_mut().flat_map(|draw| draw.instances.iter_mut()) {
        let cx = (glyph.position[0] + glyph.size[0] * 0.5) as i32;
        let cy = (glyph.position[1] + glyph.size[1] * 0.5) as i32;
        if panel.contains(cx, cy) {
            glyph.tint = glyph.tint.map(|c| c * keep);
        }
    }
}

/// VERA's room's own text: the shell's yellow, and a dim yellow on what is
/// closed or busy (the roster's redesign).
const ROOM_TEXT_RGB: [f32; 3] = SHELL_LABEL_TEXT_RGB;
const ROOM_CLOSED_TEXT_RGB: [f32; 3] = [0.6, 0.6, 0.0];

/// The local player's row in VERA's roster: a dark red band behind it.
const ROSTER_OWN_ROW_RGB: [f32; 3] = [90.0 / 255.0, 10.0 / 255.0, 4.0 / 255.0];

/// The room's own colours by node: a header's caption in its team's tint,
/// Join grey while it is closed and white under the pointer or while it is
/// pressed, and a roster cell whose list opens white under the pointer and
/// while its list is open.
fn room_rgb(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    view: &SetupView,
    look: &RoomLook,
    id: i32,
) -> Option<[f32; 3]> {
    let id = u16::try_from(id).ok()?;
    if let Some(row) = painted_row(id, HEADER_CAPTION) {
        let header = view.headers[row].as_ref()?;
        return team_caption_tint(rules, &header.member_colors);
    }
    let combo = view.combo(id)?;
    let pointed =
        look.target == Some(id) || look.open.as_ref().is_some_and(|(open, _)| *open == id);
    // A busy player's name is dim yellow until the pointer lights it.
    if let Some((SetupColumn::Player, row)) = SetupColumn::decode(id) {
        let busy = view
            .row_icons
            .get(row)
            .and_then(|icon| icon.as_ref())
            .is_some_and(|icon| icon.busy.is_some());
        if busy && !pointed {
            return Some(ROOM_CLOSED_TEXT_RGB);
        }
    }
    (pointed && view.enabled(id) && roster_cell_opens(combo)).then_some([1.0, 1.0, 1.0])
}

/// The room's boxes by node: the roster's scrollbar; the team bar's box; a
/// group's box, lit while a press in it joins the group or the host carries
/// a row over it; the band behind the local player's row.
fn room_frame(
    view: &SetupView,
    look: &RoomLook,
    drag: Option<RowDrag>,
    id: i32,
) -> Option<FrameArt> {
    let id = u16::try_from(id).ok()?;
    match id {
        ROSTER_SCROLL => return Some(FrameArt::ListBar),
        TEAM_BAR_BOX => {
            return Some(FrameArt::Groove { inner: None });
        }
        _ => {}
    }
    if painted_row(id, OWN_ROW).is_some() {
        return Some(FrameArt::Fill {
            rgb: ROSTER_OWN_ROW_RGB,
            depth: SHELL_CONTROL_DEPTH + 0.00001,
        });
    }
    let row = usize::from(id.checked_sub(GROUP_BOX)?);
    let header = view.headers.get(row)?.as_ref()?;
    let join = team_join(row);
    let lit = drag.and_then(|drag| drag.target) == Some(row)
        || header.join.is_some()
            && view.enabled(join)
            && (look.target == Some(join) || look.pressed(join));
    Some(FrameArt::Groove {
        inner: lit.then_some(ROOM_TEXT_RGB),
    })
}

/// VERA's guest Accept once the guest accepted: its face reads Ready, in
/// place of the page's CSF caption
/// ([`crate::ui::multiplayer_setup::accept_button`]).
fn accept_face(view: &SetupView, id: u16) -> Option<String> {
    if id != ACCEPT {
        return None;
    }
    crate::ui::multiplayer_setup::accept_button(view)
        .and_then(|(label, pressed)| pressed.then_some(label))
}

/// The room's pictures by node: the emote button's, a player's badge, its
/// side picture ([`SetupRowIcon::country`]), the busy hourglass and ping of
/// VERA's roster, and a row's host or accepted icon.
fn room_picture(view: &SetupView, id: i32) -> Option<Picture> {
    let id = u16::try_from(id).ok()?;
    if id == EMOTE {
        return Some(Picture::Emote);
    }
    if let Some(row) = painted_row(id, ROW_PING) {
        let icon = view.row_icons[row].as_ref()?;
        if icon.ai {
            return None;
        }
        icon.ping_ms?;
        return Some(Picture::Ping(ping_level(icon.ping_ms)));
    }
    if let Some(row) = painted_row(id, ROW_STATUS) {
        let icon = view.row_icons[row].as_ref()?;
        // VERA's roster: the busy hourglass, else the host's or accepted icon.
        if view.dialog.modern && icon.busy.is_some() {
            let now = crate::util::time::SystemTime::now()
                .duration_since(crate::util::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let frame = ((now / HOURGLASS_FRAME_MS) % 4) as usize;
            return Some(Picture::Hourglass(frame));
        }
        let (host, accepted, pending) = crate::ui::multiplayer_setup::row_status(view, row)?;
        return Some(Picture::Status {
            host,
            accepted,
            pending,
        });
    }
    if let Some(row) = painted_row(id, BADGE) {
        return Some(Picture::Badge(view.row_icons[row].as_ref()?.badge?));
    }
    None
}

/// Random colour and Auto Start use a single centred question mark in the
/// narrow roster fields instead of the wider generic random label.
fn roster_random_marker(column: SetupColumn, choice: &SetupChoice) -> bool {
    match column {
        SetupColumn::Color => choice.swatch.is_none(),
        SetupColumn::Start => choice.value == LaunchStartPosition::Auto.shell_value(),
        _ => false,
    }
}

/// VERA's Start button while the host's countdown runs: its face reads Abort,
/// in place of the page's CSF caption. Out of a countdown the label is that
/// caption's key, which the page's own caption words.
fn start_face(view: &SetupView, id: u16) -> Option<String> {
    if id != START {
        return None;
    }
    let label = view.start_label.as_ref()?;
    let caption_key = view.page().button(id).map(|spec| spec.csf_key);
    (caption_key != Some(label.as_str())).then(|| label.clone())
}

/// The room's own texts for its widgets: the lists' faces, the page
/// buttons' captions and the trackbars' values the room words itself, and
/// its statics' words: the column labels, the roster's page line, its
/// headers' captions and Joins, the team bar's captions, a cooperative
/// map's description.
fn widget_text(
    skirmish_shell_state: &SkirmishShellState,
    strings: &Strings,
    view: &SetupView,
    layout: &MultiplayerSetupLayout,
    id: i32,
) -> Option<String> {
    let id = u16::try_from(id).ok()?;
    match id {
        ROSTER_PAGE_LINE => {
            return Some(crate::i18n::tr_fill(
                "VERA:RosterPage",
                &[
                    ("first", &(view.first_row + 1)),
                    ("last", &(view.first_row + view.page_len)),
                    ("total", &view.row_count),
                ],
            ));
        }
        LAN_AI_FILE=>return Some(crate::i18n::tr("VERA:LanAiFile")),
        LAN_AI_REVIEW=>return Some(crate::i18n::tr("VERA:LanAiReview")),
        LAN_AI_ACCEPT=>return Some(crate::i18n::tr("VERA:LanAiAccept")),
        LAN_AI_OFF=>return Some(crate::i18n::tr("VERA:LanAiOff")),
        TEAMS_CAPTION => return Some(crate::i18n::tr("VERA:Teams")),
        ROOM_SIZE_CAPTION => return Some(crate::i18n::tr("VERA:RoomSize")),
        COOPERATIVE_TEXT => return view.cooperative_description.clone(),
        id if (COLUMN_LABEL..ROSTER_PAGE_LINE).contains(&id) => {
            let (key, _) = column_label(view, layout, usize::from(id - COLUMN_LABEL))?;
            return Some(strings.label(key, key));
        }
        _ => {}
    }
    if let Some(row) = painted_row(id, HEADER_CAPTION) {
        return Some(view.headers[row].as_ref()?.caption.clone());
    }
    if let Some(row) = team_join_row(id) {
        return view.headers.get(row)?.as_ref()?.join.clone();
    }
    // A list's face shows its pick, a colour as its swatch alone.
    if let Some(combo) = view.combo(id) {
        let selected = combo.selected.and_then(|row| combo.choices.get(row));
        if selected.is_some_and(|choice| {
            SetupColumn::decode(id).is_some_and(|(column, _)| roster_random_marker(column, choice))
        }) {
            return Some("?".into());
        }
        return Some(
            selected
                .filter(|choice| choice.swatch.is_none())?
                .text
                .clone(),
        );
    }
    if let Some(label) = start_face(view, id) {
        return Some(label);
    }
    if let Some(spec) = view.page().button(id) {
        let key = spec.csf_key;
        let label = view.dialog.button_label(id);
        if let Some(ready) = accept_face(view, id) {
            return Some(ready);
        }
        return Some(label.map_or_else(|| strings.label(key, key), crate::i18n::tr));
    }
    let bar = view.trackbars.iter().find(|bar| bar.id == id)?;
    Some(match id {
        SPEED => {
            let context = crate::ui::shell::game_speed::SpeedContext::Network;
            context.value_text(context.stored_speed(bar.value))
        }
        CREDITS => skirmish_shell_state
            .trackbar_bounds()
            .credits_from_visual_position(bar.value)
            .to_string(),
        // 1 is Teams Off.
        TEAM_COUNT if bar.value < 2 => crate::i18n::tr("VERA:TeamsOff"),
        SUPERWEAPON_LIMIT => crate::ui::skirmish_shell::game_options::superweapon_limit_text(
            crate::rules::personal_rules::admitted_superweapon_limit(bar.value),
        ),
        CRATE_MAXIMUM | CRATE_MINIMUM => {
            crate::ui::skirmish_shell::game_options::crate_count_text(
                crate::util::play_profiles::step_value(
                    &crate::util::play_profiles::CRATE_COUNT_STEPS,
                    bar.value,
                ),
            )
        }
        CRATE_REGEN => crate::ui::skirmish_shell::game_options::crate_regen_text(
            crate::util::play_profiles::step_value(
                &crate::util::play_profiles::CRATE_REGEN_STEPS,
                bar.value,
            ),
        ),
        TIBERIUM_VALUE_PERCENT => {
            crate::ui::skirmish_shell::game_options::tiberium_value_text(
                crate::util::play_profiles::step_value(
                    &crate::util::play_profiles::TIBERIUM_PERCENT_STEPS,
                    bar.value,
                ) as u16,
            )
        }
        TIBERIUM_GROWTH_PERCENT => {
            crate::ui::skirmish_shell::game_options::tiberium_growth_text(
                crate::util::play_profiles::step_value(
                    &crate::util::play_profiles::TIBERIUM_PERCENT_STEPS,
                    bar.value,
                ) as u16,
            )
        }
        _ => return None,
    })
}

/// The game options in the order they paint, in the room or in VERA's Game
/// Options: the trackbars' captions, the five checkboxes, in Game Options
/// its own seven and Superweapon Limit, then the trackbars shown (their
/// plaques worded by [`widget_text`]).
fn option_ids(view: &SetupView, layout: &MultiplayerSetupLayout) -> Vec<u16> {
    let mut ids: Vec<u16> = OPTION_CAPTIONS.into_iter().chain(CHECKBOXES).collect();
    // VERA's Game Options: both pages' options, the box showing one page's
    // (`multiplayer_setup::sync`).
    if layout.game_options.is_some() {
        ids.extend(SESSION_CHECKBOXES);
        ids.extend([TECH_LEVEL_CAPTION, TECH_LEVEL, VERA_PATHFINDING]);
        ids.extend(ROOM_CHECKBOXES);
        ids.extend([
            SUPERWEAPON_LIMIT_CAPTION,
            SUPERWEAPON_LIMIT,
            GAME_OPTIONS_PAGE,
        ]);
        ids.extend(ECONOMY_CAPTIONS);
        ids.extend(ECONOMY_TRACKBARS);
    }
    let shown = view
        .trackbars
        .iter()
        .filter(|bar| bar.visible && OPTION_TRACKBARS.contains(&bar.id));
    ids.extend(shown.map(|bar| bar.id));
    ids
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::map::preview::PreviewStartPoint;

    /// Roster text under the open chat drawer stays drawn, darkened as the
    /// drawer's shade darkens what is under it; text beside it is untouched.
    /// The drawer used to drop every text whose clip touched it.
    #[test]
    fn open_chat_drawer_darkens_roster_text_under_it_without_hiding_it() {
        let glyph = |x: f32| SpriteInstance {
            position: [x, 100.0],
            size: [8.0, 12.0],
            tint: [1.0, 1.0, 0.0],
            alpha: 1.0,
            ..SpriteInstance::default()
        };
        let mut texts = vec![shell_text::ShellTextDraw {
            // One clip across the whole roster, as a row's text has.
            scissor: shell_text::ScissorRect { x: 0, y: 90, w: 800, h: 30 },
            instances: vec![glyph(100.0), glyph(500.0)],
        }];
        shade_texts_under(&mut texts, RectPx::new(400, 40, 380, 300), CHAT_DRAWER_SHADE);
        assert_eq!(texts[0].instances.len(), 2, "no text is dropped");
        let [beside, under] = [texts[0].instances[0], texts[0].instances[1]];
        assert_eq!(beside.tint, [1.0, 1.0, 0.0]);
        assert!(under.tint[0] > 0.0 && under.tint[0] < 0.25, "{:?}", under.tint);
        assert_eq!(under.tint[2], 0.0);
    }

    #[test]
    fn random_colour_and_auto_start_use_a_single_question_mark() {
        let choice = |value, swatch| SetupChoice {
            value,
            text: "???".into(),
            swatch,
            greyed: false,
        };
        assert!(roster_random_marker(
            SetupColumn::Start,
            &choice(LaunchStartPosition::Auto.shell_value(), None)
        ));
        assert!(!roster_random_marker(SetupColumn::Start, &choice(1, None)));
        assert!(roster_random_marker(SetupColumn::Color, &choice(-2, None)));
        assert!(!roster_random_marker(
            SetupColumn::Color,
            &choice(0, Some(0))
        ));
    }

    #[test]
    fn room_preview_numbers_are_visible_on_the_right_side_of_the_screen() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(u16::from(b'1'), 4), (u16::from(b'2'), 5)],
            3,
        );
        let bounds = PreviewSourceBounds {
            origin_x: 0,
            origin_y: 0,
            width: 100,
            height: 50,
            start_points: vec![
                PreviewStartPoint { x: 10, y: 5 },
                PreviewStartPoint { x: 90, y: 45 },
            ],
        };
        let destination = (800, 600);
        let preview_box = RectPx::new(645, 35, 144, 120);
        for picture in [(100, 50), (1000, 500)] {
            let (positions, labels) = room_preview_starts(
                &bounds,
                preview_box,
                picture,
                destination,
                ShellScale::unscaled(800, 600),
                &font,
            );
            assert_eq!(positions, [(659, 66), (774, 123)]);
            assert_eq!(labels.instances.len(), 2);
            let clip = labels.scissor.within(destination.0, destination.1).unwrap();
            for (index, glyph) in labels.instances.iter().enumerate() {
                let [x, y] = glyph.position;
                assert_eq!(glyph.size[0], (4 + index) as f32);
                assert!(
                    x >= clip.x as f32
                        && y >= clip.y as f32
                        && x + glyph.size[0] <= (clip.x + clip.w) as f32
                        && y + glyph.size[1] <= (clip.y + clip.h) as f32,
                    "start number {} is outside the visible clip {clip:?}",
                    index + 1
                );
            }
        }
    }

    /// The busy hourglass, the ping bars and the country flag resolve from a
    /// row's test data, and an unknown locale shows no flag.
    #[test]
    fn busy_ping_and_country_icons_resolve_to_their_pictures() {
        let view = |locale| SetupView {
            campaign: false,
            first_row: 0,
            row_count: 8,
            pages: vec![0],
            places: Vec::new(),
            page_len: 8,
            country_flags: false,
            vera_pathfinding: true,
            offers_takeover: false,
            roster_scroll: (0, 0),
            dialog: SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: true,
            },
            locked: false,
            short_game_locked: false,
            team_header: true,
            accept_enabled: false,
            start_rules_ready: true,
            players_ready: true,
            start_label: None,
            start_requested: false,
            auto_ready: Default::default(),
            ready_star: None,
            ready_toggle: false,
            local_ready: false,
            ready_label: None,
            combos: Vec::new(),
            trackbars: Vec::new(),
            checks: [false; 5],
            session_checks: [false; 5],
            room_checks: [false; ROOM_CHECKBOXES.len()],
            row_icons: std::array::from_fn(|row| {
                (row == 0).then_some(SetupRowIcon {
                    country: None,
                    host: false,
                    accepted: false,
                    badge: Some("badge-12"),
                    busy: Some(RoomBusy::ScoreScreen),
                    ai: false,
                    ping_ms: Some(400),
                    locale,
                    local: false,
                })
            }),
            headers: std::array::from_fn(|_| None),
            lobby_enabled: false,
            drag_rows: Vec::new(),
            mode_label: String::new(),
            map_label: String::new(),
            selected_map_index: None,
            cooperative: false,
            cooperative_description: None,
        };
        let known = view(Some(2));
        // VERA's guest Accept reads Ready once accepted; until then, and
        // for the host, the page's own caption stands.
        let mut guest = known.clone();
        guest.dialog.host = false;
        guest.ready_label = Some("Ready".into());
        assert_eq!(accept_face(&guest, ACCEPT), None);
        guest.local_ready = true;
        assert_eq!(accept_face(&guest, ACCEPT).as_deref(), Some("Ready"));
        assert_eq!(accept_face(&guest, START), None);
        assert_eq!(accept_face(&known, ACCEPT), None);
        assert!(matches!(
            room_picture(&known, i32::from(ROW_STATUS)),
            Some(Picture::Hourglass(_))
        ));
        assert!(matches!(
            room_picture(&known, i32::from(ROW_PING)),
            Some(Picture::Ping(1))
        ));
        let mut no_ping = known.clone();
        no_ping.row_icons[0].as_mut().unwrap().ping_ms = None;
        assert!(room_picture(&no_ping, i32::from(ROW_PING)).is_none());
        let mut ai_ping = known.clone();
        let ai = ai_ping.row_icons[0].as_mut().unwrap();
        ai.ai = true;
        ai.ping_ms = Some(400);
        assert!(room_picture(&ai_ping, i32::from(ROW_PING)).is_none());
        let counting = SetupView {
            start_label: Some("Abort".into()),
            ..view(Some(2))
        };
        assert_eq!(start_face(&counting, START).as_deref(), Some("Abort"));
        assert_eq!(start_face(&counting, CHOOSE_MAP), None);
        assert_eq!(start_face(&view(Some(2)), START), None);
        // Out of a countdown the face is the page's worded caption, never
        // the raw key.
        let idle = SetupView {
            start_label: Some("GUI:StartGame".into()),
            ..view(Some(2))
        };
        assert_eq!(
            idle.page().button(START).map(|spec| spec.csf_key),
            Some("GUI:StartGame")
        );
        assert_eq!(start_face(&idle, START), None);
        assert!(matches!(
            room_picture(&known, i32::from(BADGE)),
            Some(Picture::Badge("badge-12"))
        ));
        for busy in [
            RoomBusy::ScoreScreen,
            RoomBusy::Joining,
            RoomBusy::MapDownload,
            RoomBusy::InMatch,
        ] {
            let mut sample = view(Some(2));
            sample.row_icons[0].as_mut().unwrap().busy = Some(busy);
            assert!(matches!(
                room_picture(&sample, i32::from(ROW_STATUS)),
                Some(Picture::Hourglass(_))
            ));
            assert!(!busy.label_key().is_empty());
        }
        let unknown = view(Some(99));
        assert!(room_picture(&unknown, i32::from(ROW_COUNTRY)).is_none());
    }
}
