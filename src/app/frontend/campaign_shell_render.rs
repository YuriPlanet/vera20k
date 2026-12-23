//! Render glue for the campaign selection dialog `0x94`
//! (`ui::campaign_shell`): the dialog paint (background art and right panel),
//! the faction emblems and their captions or Ares's campaign list with its
//! heading and summary, the difficulty slider and its labels, the heading,
//! monitor, status line and the right panel's buttons.

use anyhow::Result;

use crate::app::frontend::frontend_owners::CampaignShellOwner;
use crate::app::frontend::main_menu_shell_render::{self as main_menu, push_list_backing};
use crate::app::frontend::menu_page_render::{
    FamilyFrame, FamilyPage, encode_family_page, family_art_ready, page_panel_state,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::{ShellChromeOwner, ShellSlideKind};
use crate::app::frontend::shell_cursor::ShellCursorContext;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_pass::TexturedDraw;
use crate::app::input::state::MatchInputState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::main_menu_shell_chrome::{CampaignShellArt, MainMenuShellChromeEntry};
use crate::render::movie_backdrop::WidePage;
use crate::render::shell_paint::{
    PARENT_BACKGROUND_DEPTH, PaintLabel, SHELL_TEXT_RGB_ENABLED, STATIC_IMAGE_DEPTH,
    push_entry_crop_scaled, push_entry_scaled,
};
use crate::ui::campaign_shell::{
    CAMPAIGN_LIST, CAMPAIGN_PAGE, CampaignLayout, CampaignMenu, CampaignShellState, DIFFICULTY_MAX,
    EMBLEMS, LOAD_BUTTON, ares_list,
};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellAlign;
use crate::ui::shell::geom::{RectPx, ShellScale, centred_in_window};
use crate::ui::shell::slide::ShellFrameWave;
use crate::ui::single_player_shell::SinglePlayerShellState;
use vera20k_gui::shell::trackbar::TrackbarRange;

/// Frame counts of the emblems by slot; 0 where no emblem shows.
pub fn emblem_frame_counts(campaign_art: Option<&CampaignShellArt>) -> [usize; 4] {
    campaign_art.map_or([0; 4], |art| art.emblems.each_ref().map(Vec::len))
}

/// An emblem frame as its kind-4 static paints it in `window`, authored
/// pixels (`0x0061595E..0x0061597E`): centred along an axis where the window
/// is larger, clipped to it where the shape is larger, as an image in an
/// Ares emblem's narrower window is.
fn push_emblem(
    out: &mut Vec<SpriteInstance>,
    entry: MainMenuShellChromeEntry,
    window: RectPx,
    scale: ShellScale,
) {
    let (w, h) = entry.native_size();
    let (x, y) = centred_in_window(window, w, h);
    if w <= window.w && h <= window.h {
        push_entry_scaled(out, entry, x, y, scale, STATIC_IMAGE_DEPTH);
    } else {
        push_entry_crop_scaled(out, entry, (x, y), window, scale, STATIC_IMAGE_DEPTH);
    }
}

/// Whether the page paints the dialog's own background: a wide page has a
/// picture or its blurred copy in its place. RA2 mode's emblems are opaque
/// strips of that background, so there it stays under them, unless the
/// player's RA2 picture (`ra2_picture`) replaces it.
fn own_background(layout: &CampaignLayout, ra2_mode: bool, ra2_picture: bool) -> bool {
    !layout.page.is_wide() || (ra2_mode && !ra2_picture)
}

/// The difficulty trackbar in its `window` (`0x0061D950` paint): the area it
/// saved under itself, one unit darker, over (w+1)x(h+1); the TRAKGRIP
/// thumb; then the two bevel boxes (`0x0061E204`, `0x0061E269`) over both.
fn push_slider(
    out: &mut Vec<SpriteInstance>,
    art: &CampaignShellArt,
    (window, scale): (RectPx, ShellScale),
    background_origin: (i32, i32),
    own_background: bool,
    position: i32,
) {
    // The native metrics below (the one-pixel saved area, the 22-pixel thumb and
    // the frame's two-pixel border) are authored numbers: the window maps back
    // first and the art is stretched, so paint and press track the same rail.
    let slider = scale.base_rect(window);
    // A wide page has its own ground there ([`wide_grounds`]).
    if let Some(dark) = art.background_dark.filter(|_| own_background) {
        push_entry_crop_scaled(
            out,
            dark,
            background_origin,
            RectPx::new(slider.x, slider.y, slider.w + 1, slider.h + 1),
            scale,
            PARENT_BACKGROUND_DEPTH - 0.00001,
        );
    }
    if let Some(thumb) = art.slider_thumb {
        let range = TrackbarRange::new(0, DIFFICULTY_MAX, 1).with_plaque(false);
        let x = slider.x + range.thumb_left(position, slider.w);
        let y = slider.y + (slider.h - 22) / 2;
        push_entry_scaled(out, thumb, x, y, scale, STATIC_IMAGE_DEPTH - 0.00001);
    }
    if let Some(frame) = art.slider_frame {
        push_entry_scaled(
            out,
            frame,
            slider.x - 2,
            slider.y - 2,
            scale,
            STATIC_IMAGE_DEPTH - 0.00002,
        );
    }
}

/// The dialog's own paint and the children it shows: on Ares's list, the
/// list's backing in its `window`, with its scrollbar's when it shows one.
fn campaign_sprites(
    campaign: Option<&CampaignShellState>,
    art: &CampaignShellArt,
    layout: &CampaignLayout,
    children: bool,
    own_background: bool,
    list_box: Option<(RectPx, Option<RectPx>)>,
) -> Vec<SpriteInstance> {
    let mut out = Vec::new();
    let scale = layout.scale;
    // Background_Overlay (`0x0072E730`) at `[0x00B0FC1C]`: centred only from
    // 1024x768 up (`0x0072EC70`). A scaled dialog starts at the authored
    // origin instead, which the scale places in the window, and a wide one
    // moves with the emblems.
    let background_origin = if layout.page.is_wide() {
        (-layout.page.wide_shift(), 0)
    } else if scale.is_unscaled() {
        crate::ui::shell::geom::dialog_origin(layout.page.screen.w, layout.page.screen.h)
    } else {
        (0, 0)
    };
    if let Some(background) = art.background.filter(|_| own_background) {
        push_entry_scaled(
            &mut out,
            background,
            background_origin.0,
            background_origin.1,
            scale,
            PARENT_BACKGROUND_DEPTH,
        );
    }
    let Some(campaign) = campaign.filter(|_| children) else {
        return out;
    };
    push_slider(
        &mut out,
        art,
        (layout.slider_rect(campaign.menu()), scale),
        background_origin,
        own_background,
        campaign.difficulty(),
    );
    // A wide page has its own ground there too.
    if let Some((window, bar)) = list_box.filter(|_| own_background) {
        let backgrounds = (art.background, art.background_dark);
        let screen = (layout.page.screen.w, layout.page.screen.h);
        push_list_backing(&mut out, backgrounds, screen, scale, window, bar);
    }
    for (slot, frames) in art.emblems.iter().enumerate() {
        let Some(window) = layout.emblem_rect(campaign.menu(), slot) else {
            continue;
        };
        let Some(entry) = frames.get(campaign.emblem(slot).shown_frame()).copied() else {
            continue;
        };
        push_emblem(&mut out, entry, scale.base_rect(window), scale);
    }
    out
}

fn campaign_labels<'a>(
    campaign: Option<&'a CampaignShellState>,
    process_assets: &'a ProcessAssets,
    strings: &'a Strings,
    layout: &CampaignLayout,
    children: bool,
    ra2_mode: bool,
) -> Vec<PaintLabel<'a>> {
    let Some(campaign) = campaign.filter(|_| children) else {
        return Vec::new();
    };
    let label = |key, rect, align| PaintLabel {
        text: strings.text(key).into(),
        rect,
        align,
        rgb: SHELL_TEXT_RGB_ENABLED,
        path_a_reveal: None,
    };
    let menu = campaign.menu();
    if let Some(list) = menu.list() {
        // updateMenu: the Allied caption heads the list, the Soviet caption,
        // left-aligned and wrapped, holds the summary that hook 0x52EC18
        // sets: none (a null text clears the static, 0x00611BC1) until a
        // campaign with a `Summary` is selected.
        let list = layout.list(list);
        let summary = (campaign.listed())
            .and_then(|index| process_assets.campaigns()?.get(index))
            .map(crate::rules::campaigns::CampaignDefinition::summary)
            .filter(|summary| !summary.is_empty())
            .zip(list.summary)
            .map(|(key, rect)| label(key, rect, ShellAlign::NONE));
        let caption = label("GUI:SelectCampaign", list.caption, ShellAlign::H_CENTER);
        let difficulty = [
            label("GUI:Difficulty", list.difficulty_label, ShellAlign::NONE),
            label(
                campaign.difficulty_label_key(),
                list.difficulty_value,
                ShellAlign::H_RIGHT,
            ),
        ];
        return std::iter::once(caption)
            .chain(difficulty)
            .chain(summary)
            .collect();
    }
    // game.exe RT_DIALOG 0x94 (0x00BBE210) has no emblem caption statics.
    // gamemd.exe has 0x7A7 and 0x7A8 for the Allied and Soviet captions; Ares
    // adds 0x7A9 and 0x7AA and shows each slot's beside its emblem.
    let captions = (0..EMBLEMS.len()).filter(|_| !ra2_mode).filter_map(|slot| {
        let caption = menu.campaign(slot)?.caption;
        Some(label(
            caption,
            layout.caption_rect(menu, slot)?,
            ShellAlign::H_CENTER,
        ))
    });
    let difficulty = [
        label("GUI:Difficulty", layout.difficulty_label, ShellAlign::NONE),
        label(
            campaign.difficulty_label_key(),
            layout.difficulty_value,
            ShellAlign::H_RIGHT,
        ),
    ];
    captions.chain(difficulty).collect()
}

/// VERA: the darker grounds of a wide page without the dialog's own
/// background, behind the slider with its labels, behind the captions'
/// text, and on Ares's list behind its rows and the summary.
fn wide_grounds(
    bit_font: &BitFont,
    layout: &CampaignLayout,
    menu: &CampaignMenu,
    labels: &[PaintLabel<'_>],
    own_background: bool,
) -> Vec<RectPx> {
    use crate::ui::skirmish_shell::choose_map_page::text_shade;
    if own_background || labels.is_empty() {
        return Vec::new();
    }
    let factor = layout.scale.factor();
    let shade = |label: &PaintLabel<'_>| {
        let width = (label.rect.w as f32 / factor).max(1.0) as u32;
        let lines = bit_font.wrap_layout(&label.text, width);
        let size = [lines.width, lines.height].map(|side| (side as f32 * factor).ceil() as i32);
        text_shade(label.rect, (size[0], size[1]), false, layout.scale)
    };
    let caption = |label: &&PaintLabel<'_>| {
        label.align == ShellAlign::H_CENTER && !label.text.is_empty()
    };
    let mut grounds = vec![layout.difficulty_ground(menu)];
    grounds.extend(labels.iter().filter(caption).map(shade));
    if let Some(list) = menu.list().map(|list| layout.list(list)) {
        grounds.push(list.list);
        let summary = |label: &&PaintLabel<'_>| Some(label.rect) == list.summary;
        grounds.extend(labels.iter().filter(summary).map(|label| {
            let (text, pad) = (shade(label), (8.0 * factor).round() as i32);
            RectPx::new(label.rect.x - pad, text.y, label.rect.w + 2 * pad, text.h)
        }));
    }
    grounds
}

/// Ares supplies the Play Mission label. If only the list settings are
/// installed, use the same localized Start Game caption as the client catalog.
fn play_mission_fallback(strings: &Strings, id: i32) -> Option<String> {
    if id != i32::from(LOAD_BUTTON) || crate::i18n::show_string_keys() {
        return None;
    }
    let table = strings.table()?;
    let label = ares_list::PAGE.button(LOAD_BUTTON)?.csf_key;
    if table.get(label).is_some() {
        return None;
    }
    table.get("GUI:StartGame").map(str::to_owned)
}

/// Paint dialog `0x94`. Returns `false` when its art is missing.
pub fn render_campaign_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    single_player_shell_state: &SinglePlayerShellState,
    campaign_shell: &mut CampaignShellOwner,
    exit_wave: Option<&ShellFrameWave>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    if !family_art_ready(renderer, shell_art, process_assets, settings) {
        return Ok(false);
    }
    if let Some(rows) = process_assets.client_campaigns() {
        return Ok(render_catalog(
            platform,
            renderer,
            shell_art,
            chrome,
            campaign_shell,
            exit_wave,
            dialogs,
            shell_layout,
            input,
            match_presentation,
            cursor_ctx,
            rules,
            strings,
            encoder,
            destination,
            rows,
        ));
    }
    if !crate::app::shell_campaign::ensure_campaign_art(renderer, campaign_shell, shell_layout, process_assets) {
        return Ok(false);
    }
    let wide = shell_layout.wide();
    let layout = shell_layout::campaign_layout(&renderer.gpu, wide);
    let page = FamilyPage::Campaign;
    let tree = page.tree(
        &renderer.gpu,
        single_player_shell_state,
        campaign_shell.state(),
        dialogs,
        wide,
    );
    let status_key = page.status_key(dialogs);
    let panel = page_panel_state(
        shell_art,
        chrome,
        exit_wave,
        strings,
        ShellSlideKind::Campaign,
        true,
        status_key.as_deref(),
        layout.page.status_help,
        None,
        None,
    );
    // The teardown slide's repaint leaves every child blank.
    let children = !panel.leaving;
    let art = campaign_shell.art().expect("ensured before render");
    let ra2_mode = crate::util::ra2_launch::enabled();
    let ra2_picture = if ra2_mode && layout.page.is_wide() {
        let background = layout.page.wide_content(RectPx::new(0, 0, 632, 568));
        let page = WidePage::CampaignRa2;
        main_menu::wide_aligned_draws(renderer, shell_art, &layout.page, background, page)
    } else {
        None
    };
    let own_background = own_background(&layout, ra2_mode, ra2_picture.is_some());
    let title = CAMPAIGN_PAGE.title_key;
    let stock = CampaignMenu::Stock;
    let menu = campaign_shell.state().map_or(&stock, CampaignShellState::menu);
    let mut frame = FamilyFrame::new("Campaign Shell", layout.page(menu), panel, title).on(
        dialogs,
        page.dialog(),
        &tree,
    );
    let text_of = |id| play_mission_fallback(strings, id);
    frame.style.text_of = Some(&text_of);
    // Ares's list and its node, which the teardown slide leaves blank.
    let list = menu.list().filter(|_| children).and_then(|list| {
        let (gui, root) = frame.buttons?;
        Some((list, gui, root, gui.find_id(root, CAMPAIGN_LIST.into())?))
    });
    let list_box = list.map(|(list, gui, _, node)| {
        let bar = gui
            .list_geometry(node)
            .and_then(|geometry| geometry.scrollbar);
        (layout.list(list).list, bar)
    });
    let picture = match ra2_mode {
        true => WidePage::CampaignRa2,
        false => WidePage::Campaign,
    };
    frame.wide = ra2_picture.or_else(|| {
        main_menu::wide_still_draws(
            renderer,
            shell_art,
            campaign_shell
                .art()
                .and_then(|art| art.wide_background.as_ref()),
            layout.page(menu),
            picture,
        )
    });
    frame.labels = campaign_labels(
        campaign_shell.state(),
        process_assets,
        strings,
        &layout,
        children,
        ra2_mode,
    );
    let grounds = wide_grounds(
        &renderer.bit_font,
        &layout,
        menu,
        &frame.labels,
        own_background,
    );
    if !grounds.is_empty() {
        let draw = main_menu::wide_grounds(shell_art, &grounds);
        frame.under.extend(draw);
    }
    frame.under.push(TexturedDraw {
        texture: &art.texture,
        instances: campaign_sprites(
            campaign_shell.state(),
            art,
            &layout,
            children,
            own_background,
            list_box,
        ),
    });
    if let Some((list, gui, root, node)) = list
        && let (Some(geometry), Some(view)) = (gui.list_geometry(node), gui.list_view(node))
    {
        use crate::app::frontend::skirmish_shell_render::gui_paint::{
            GuiStyle, paint_gui_ids_into,
        };
        // Hook 0x52F00B's rows: each campaign's `Description`; only the
        // rows the list shows are named.
        let campaigns = process_assets.campaigns();
        let shown = view.top..view.top.saturating_add(geometry.visible_rows);
        let rows_of = |id| {
            (id == i32::from(CAMPAIGN_LIST)).then(|| {
                let rows = list.campaigns().iter().take(shown.end).enumerate();
                rows.map(|(row, &index)| {
                    let description = (campaigns.and_then(|campaigns| campaigns.get(index)))
                        .filter(|_| shown.contains(&row))
                        .map(|campaign| campaign.description(|key| strings.text(key)));
                    (description.unwrap_or_default(), u32::MAX)
                })
                .collect()
            })
        };
        let style = GuiStyle {
            rows_of: Some(&rows_of),
            ..Default::default()
        };
        paint_gui_ids_into(
            &mut frame.over,
            &platform.ime,
            &renderer.bit_font,
            shell_art,
            dialogs,
            rules,
            strings,
            gui,
            root,
            [CAMPAIGN_LIST],
            layout.scale,
            style,
        );
    }
    encode_family_page(
        platform,
        renderer,
        shell_art,
        chrome,
        dialogs,
        input,
        match_presentation,
        cursor_ctx,
        rules,
        strings,
        encoder,
        destination,
        frame,
    );
    Ok(true)
}

/// Launcher mission catalogs use the same list, trackbar, buttons and panel
/// art as the other family pages. The chapter and group follow the selected row.
fn render_catalog(
    platform: &mut PlatformState,
    renderer: &RendererState,
    shell_art: &ShellArt,
    chrome: &mut ShellChromeOwner,
    campaign_shell: &CampaignShellOwner,
    exit_wave: Option<&ShellFrameWave>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    cursor_ctx: ShellCursorContext,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    rows: &[crate::assets::client_install::ClientCampaign],
) -> bool {
    use crate::app::frontend::movies_credits_render::family_list_view;
    use crate::app::frontend::skirmish_shell_render::gui_paint::{GuiStyle, paint_gui_ids_into};
    use crate::ui::campaign_shell::{CAMPAIGN_DIALOG, DIFFICULTY_SLIDER, catalog};
    let Some(campaign) = campaign_shell.state() else {
        return false;
    };
    let difficulty = campaign.difficulty();
    let difficulty_key = campaign.difficulty_label_key();
    let layout = shell_layout::campaign_catalog_layout(&renderer.gpu, shell_layout.wide());
    catalog::sync(dialogs, &layout, rows, difficulty);
    let status_key = FamilyPage::Campaign.status_key(dialogs);
    let panel = page_panel_state(
        shell_art,
        chrome,
        exit_wave,
        strings,
        ShellSlideKind::Campaign,
        true,
        status_key.as_deref(),
        layout.page.status_help,
        None,
        None,
    );
    let leaving = panel.leaving;
    let mut frame = FamilyFrame::new(
        "Campaign Missions",
        &layout.page,
        panel,
        CAMPAIGN_PAGE.title_key,
    );
    let is_wide = layout.page.is_wide();
    frame.backdrop = !is_wide;
    frame.wide = main_menu::wide_still_draws(
        renderer,
        shell_art,
        campaign_shell
            .art()
            .and_then(|art| art.wide_background.as_ref()),
        &layout.page,
        WidePage::Campaign,
    );
    let controller = &*dialogs;
    frame.buttons = controller
        .root_in(CAMPAIGN_DIALOG)
        .map(|root| (controller.gui(), root));
    if !leaving
        && let Some((gui, root)) = frame.buttons
        && let Some((geometry, view)) = family_list_view(controller, CAMPAIGN_DIALOG)
    {
        let selected = view.selected.and_then(|index| rows.get(index));
        if is_wide {
            let difficulty = selected.is_some_and(|row| !row.no_difficulty);
            let grounds = layout.wide_grounds(difficulty);
            let draw = main_menu::wide_grounds(shell_art, &grounds);
            frame.under.extend(draw);
        } else {
            frame.list_boxes.push((layout.list, geometry.scrollbar));
        }
        let text_of = |id| match id {
            id if id == i32::from(catalog::GROUP) => {
                let group = selected
                    .map(|row| {
                        [&row.chapter, &row.group]
                            .into_iter()
                            .map(String::as_str)
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" / ")
                    })
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| strings.text("GUI:SelectMission"));
                Some(
                    renderer
                        .bit_font
                        .truncate_to_width(
                            &group,
                            layout.page.scale.base_rect(layout.list).w.max(0) as u32,
                        )
                        .into_owned(),
                )
            }
            id if id == i32::from(catalog::DIFFICULTY_LABEL) => Some(format!(
                "{}  {}",
                strings.text("GUI:Difficulty"),
                strings.text(difficulty_key)
            )),
            _ => None,
        };
        let shown = view.top..view.top.saturating_add(geometry.visible_rows);
        let width = (layout.page.scale.base_rect(geometry.row(0)).w - 4).max(0) as u32;
        let rows_of = |id| {
            (id == i32::from(catalog::LIST)).then(|| {
                rows.iter()
                    .take(shown.end)
                    .enumerate()
                    .map(|(i, row)| {
                        if !shown.contains(&i) {
                            return (String::new(), u32::MAX);
                        }
                        let name = if row.description.is_empty() {
                            &row.id
                        } else {
                            &row.description
                        };
                        let title = strings
                            .table()
                            .and_then(|csf| csf.get(name))
                            .unwrap_or(name);
                        let color = if row.enabled { u32::MAX } else { 0x808080 };
                        (
                            renderer
                                .bit_font
                                .truncate_to_width(title, width)
                                .into_owned(),
                            color,
                        )
                    })
                    .collect()
            })
        };
        let style = GuiStyle {
            rows_of: Some(&rows_of),
            text_of: Some(&text_of),
            ..Default::default()
        };
        paint_gui_ids_into(
            &mut frame.over,
            &platform.ime,
            &renderer.bit_font,
            shell_art,
            dialogs,
            rules,
            strings,
            gui,
            root,
            [
                catalog::GROUP,
                catalog::LIST,
                catalog::DIFFICULTY_LABEL,
                DIFFICULTY_SLIDER,
            ],
            layout.page.scale,
            style,
        );
    }
    encode_family_page(
        platform,
        renderer,
        shell_art,
        chrome,
        dialogs,
        input,
        match_presentation,
        cursor_ctx,
        rules,
        strings,
        encoder,
        destination,
        frame,
    );
    true
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::MediaArchiveMode;

    /// RA2 mode's emblems carry its background, which a wide page keeps
    /// unless the player's RA2 picture replaces it.
    #[test]
    fn a_wide_page_keeps_the_background_ra2_modes_emblems_need() {
        use crate::ui::campaign_shell::{compute_layout, compute_wide_layout};
        let wide = compute_wide_layout(1920, 1080).unwrap();
        assert!(!own_background(&wide, false, false));
        assert!(own_background(&wide, true, false));
        assert!(!own_background(&wide, true, true));
        let retail = compute_layout(800, 600);
        assert!(own_background(&retail, false, false));
        assert!(own_background(&retail, true, false));
    }

    #[test]
    fn play_mission_falls_back_only_when_the_mod_has_no_label() {
        use crate::assets::csf_file::test_csf;

        let load = i32::from(LOAD_BUTTON);
        let mut table = test_csf(&[("GUI:StartGame", "Spiel starten")]);
        let stock = Strings::new(Some(table.clone()));
        assert_eq!(
            play_mission_fallback(&stock, load).as_deref(),
            Some("Spiel starten")
        );
        table.set_override("GUI:PlayMission", "Mission spielen");
        let custom = Strings::new(Some(table));
        assert_eq!(play_mission_fallback(&custom, load), None);
    }

    #[test]
    fn campaign_labels_follow_the_launch_mode() {
        let menu = crate::ui::campaign_shell::CampaignMenu::Stock;
        let campaign = Some(CampaignShellState::open(1, menu));
        let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let strings = Strings::new(None);

        let layout = crate::ui::campaign_shell::compute_layout(800, 600);
        let ra2_labels = campaign_labels(campaign.as_ref(), &assets, &strings, &layout, true, true);
        let yr_labels = campaign_labels(campaign.as_ref(), &assets, &strings, &layout, true, false);

        assert_eq!(
            ra2_labels
                .iter()
                .map(|label| label.rect)
                .collect::<Vec<_>>(),
            [layout.difficulty_label, layout.difficulty_value]
        );
        assert_eq!(
            yr_labels.iter().map(|label| label.rect).collect::<Vec<_>>(),
            [
                layout.caption(crate::ui::campaign_shell::CampaignSide::Allied),
                layout.caption(crate::ui::campaign_shell::CampaignSide::Soviet),
                layout.difficulty_label,
                layout.difficulty_value,
            ]
        );
    }
}
