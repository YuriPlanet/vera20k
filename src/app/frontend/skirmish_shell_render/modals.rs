//! Modal sprite helpers for the skirmish shell renderer.
//!
//! Covers Choose Map and validation modal instance construction.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::render::batch::SpriteInstance;
use crate::render::shell_paint;
use crate::render::skirmish_shell_chrome::{SkirmishShellChromeAtlas, SkirmishShellChromeEntry};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::LOWER_STRIP_H;
use crate::ui::skirmish_shell::{ChooseMapModalLayout, RectPx, SkirmishShellLayout};

use super::chrome::{
    common_shell_origin, push_entry_grown, push_lower_strip_instance, push_rect_outline,
    push_right_panel_base_instances, push_solid_rect,
};
use super::draw_order::{GenericBackgroundRole, generic_background_role};
use super::{
    OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68, SHELL_DROPDOWN_DEPTH, SHELL_MODAL_BG_RGB,
    SHELL_PARENT_BACKGROUND_DEPTH,
};

const VALIDATION_MODAL_SPRITE_DEPTHS: shell_paint::ModalDepths = shell_paint::ModalDepths {
    background: SHELL_DROPDOWN_DEPTH - 0.00014,
    button: SHELL_DROPDOWN_DEPTH - 0.00016,
    text: 0.0,
};

/// Ordinary saved-load F0: 559D60 -> 623230, mode-2 paint 621E90. The original
/// copies its existing AlternateSurface backing, overlays the selected side's
/// PUDLGBG frame, and paints the plain left/top Static. It neither regenerates a
/// parent shell nor draws Cancel. Executed controls: saved_game_layout.json.
pub fn render_saved_game_loading(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    shell_art: &ShellArt,
    screen: &GameScreen,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    match_presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    saved_games: &mut SavedGamesPage,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    use super::in_game_shell::{
        InGameShellFrame, ShellFrameArt, ShellFrameCursor, ShellFrameOverlay,
    };
    use crate::ui::shell::modal::{menu_area, message_box_parts};

    // An in-match load paints over the match frame at its source size and
    // zooms with it; a menu load paints over the menu at the window's size.
    let frame = (
        renderer.window_chrome_width(screen),
        renderer.window_chrome_height(screen),
    );
    let restored = renderer
        .shell_surface_presenter
        .restore_cursor_free_composition(
            &renderer.retail_screenshot_frame_cache,
            renderer.gpu.device(),
            encoder,
            frame,
            renderer.upscale_pass.as_ref(),
        );
    let art = match restored {
        Ok(true) => ShellFrameArt::Retained,
        Ok(false) => ShellFrameArt::Clear,
        Err(error) => {
            log::warn!("Saved-game progress has no compatible retained backing: {error:#}");
            ShellFrameArt::Clear
        }
    };
    let atlas = shell_art.skirmish_chrome().expect("loading shell chrome");
    // 559D60 shows F0 before 69BB40 clears Session+30D8. An active load thus
    // starts with its current side; a menu load starts with the neutral assets.
    let in_match = *screen == GameScreen::InGame;
    let side = in_match.then(|| {
        crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
            sim_runtime,
            match_presentation,
            rules,
        )
    });
    let (width, height) = (frame.0 as i32, frame.1 as i32);
    // F0 is CE's box: its body over a Cancel it keeps hidden.
    let area = match in_match {
        true => RectPx::new(0, 0, width, height),
        false => menu_area(width, height),
    };
    let layout = message_box_parts(1, area);
    let body = strings.label("TXT_LOADING", "Mission is loading. Please wait...");
    let shell_box = crate::ui::shell::modal::ShellBox::new(
        crate::ui::shell::descriptor::DialogResourceId(0xF0),
        body,
    );
    // Its widgets, which only this paint keeps.
    let loading_box = saved_games.lay_out_loading_box(&shell_box, &layout);
    // A zoomed match's text is drawn in the window (`window_ui`).
    let raster = crate::app::presentation::window_ui::shell_raster(
        platform,
        renderer,
        screen,
        match_presentation,
        settings,
        false,
    )
    .unwrap_or(crate::render::bit_font::TextRaster::NATIVE);
    let frame_raster = renderer.bit_font.set_raster(raster);
    let look = super::BoxLook::new(
        atlas.mode_two_dialog_background(side),
        VALIDATION_MODAL_SPRITE_DEPTHS,
    );
    let tree = super::controller_tree(loading_box, shell_box.dialog);
    let modal = super::paint_shell_box(
        &platform.ime,
        &renderer.bit_font,
        shell_art,
        dialogs,
        rules,
        strings,
        Some(atlas),
        tree,
        &shell_box,
        &layout,
        |_| false,
        look,
    );
    let painted = super::in_game_shell::render_shell_frame(
        platform,
        renderer,
        shell_art,
        screen,
        None,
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
            art: Vec::new(),
            controls: modal.sprites,
            texts: modal.text,
            label: "Saved Game Loading F0",
        },
        art,
        ShellFrameOverlay::default(),
        ShellFrameCursor::Hidden,
    );
    renderer.bit_font.set_raster(frame_raster);
    painted
}

pub fn choose_map_background_entry(
    atlas: &SkirmishShellChromeAtlas,
    layout: &ChooseMapModalLayout,
) -> Option<SkirmishShellChromeEntry> {
    // `0x0072E730` draws the small shape at 640 wide and the large one
    // (loaded only at exactly 800) elsewhere. A stretched chooser is authored at
    // 800, so it takes the large shape instead of falling back to a flat rect.
    match layout.authored_width() {
        640 => atlas.choose_map_background_640_customize_battle,
        800 => atlas.choose_map_background_800_customize_battle,
        _ => None,
    }
}

pub fn shell_content_fallback_rect(layout: &SkirmishShellLayout) -> RectPx {
    let (origin_x, origin_y) = layout.shell_origin();
    let strip_h = (LOWER_STRIP_H as f32 * layout.scale.factor()).round() as i32;
    RectPx::new(
        origin_x,
        origin_y,
        (layout.right_panel.top.x - origin_x).max(0),
        (layout.shell_height() - strip_h).max(0),
    )
}

/// VERA: how bright Choose Map draws its background art, so list text
/// reads over it. gamemd draws it at full brightness, as the saved-seed
/// browser on the same art still does.
pub const CHOOSE_MAP_BACKGROUND_BRIGHTNESS: f32 = 0.8;

pub fn push_choose_map_background_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    shell_layout: &SkirmishShellLayout,
    modal_layout: &ChooseMapModalLayout,
    brightness: f32,
) {
    if let Some(background) = choose_map_background_entry(atlas, modal_layout) {
        let (x, y) = modal_layout
            .scale
            .dialog_origin_or((modal_layout.screen.x, modal_layout.screen.y));
        push_entry_grown(
            out,
            background,
            x,
            y,
            modal_layout.scale,
            SHELL_PARENT_BACKGROUND_DEPTH,
        );
        if let Some(art) = out.last_mut() {
            art.tint = [brightness; 3];
        }
    } else {
        let fallback = shell_content_fallback_rect(shell_layout);
        push_solid_rect(
            out,
            atlas,
            fallback,
            SHELL_MODAL_BG_RGB,
            SHELL_DROPDOWN_DEPTH - 0.00008,
        );
        push_rect_outline(
            out,
            atlas,
            fallback,
            OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68,
            SHELL_DROPDOWN_DEPTH - 0.00009,
        );
    }
}

/// Subtle translucent dark tint inside classic 4:3 Choose Map's lists so
/// yellow bitmap text stays crisp over bright backdrop highlights while
/// letting the original artwork show through.
const CHOOSE_MAP_LIST_SHADE: f32 = 0.45;
/// Slightly deeper tint inside the search and filter wells, strictly inside
/// their two-pixel bevels, to ground the bottom control bar.
const CHOOSE_MAP_CONTROL_SHADE: f32 = 0.55;

/// VERA: classic 4:3 Choose Map's translucent dark wells inside both lists,
/// the search box and the filter combos, drawn only when the backdrop art is
/// present.
pub fn push_choose_map_control_shades(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &ChooseMapModalLayout,
) {
    if choose_map_background_entry(atlas, layout).is_none() {
        return;
    }
    let Some(pixel) = atlas.white_pixel else {
        return;
    };
    let depth = SHELL_PARENT_BACKGROUND_DEPTH;
    for window in [layout.mode_list, layout.map_list] {
        let inside = RectPx::new(
            window.x + 1,
            window.y + 1,
            (window.w - 1).max(0),
            (window.h - 1).max(0),
        );
        out.push(shell_paint::wide_shade(
            pixel,
            inside,
            CHOOSE_MAP_LIST_SHADE,
            depth,
        ));
    }
    push_beveled_control_shades(
        out,
        pixel,
        &[
            layout.map_search,
            layout.map_filters[0],
            layout.map_filters[1],
        ],
        CHOOSE_MAP_CONTROL_SHADE,
        depth,
    );
}

fn push_beveled_control_shades(
    out: &mut Vec<SpriteInstance>,
    pixel: SkirmishShellChromeEntry,
    rects: &[RectPx],
    alpha: f32,
    depth: f32,
) {
    for &rect in rects {
        let inside = RectPx::new(
            rect.x + 2,
            rect.y + 2,
            (rect.w - 4).max(0),
            (rect.h - 4).max(0),
        );
        if inside.w > 0 && inside.h > 0 {
            out.push(shell_paint::wide_shade(pixel, inside, alpha, depth));
        }
    }
}

/// VERA: the darker grounds of the wide chooser's lists, search box and
/// filter combos, over the picture drawn under this batch in place of its
/// background.
pub fn push_wide_choose_map_list_shades(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &ChooseMapModalLayout,
) {
    let windows = [layout.mode_list, layout.map_list];
    push_wide_shades(out, atlas, &windows);
    let Some(pixel) = atlas.white_pixel else {
        return;
    };
    push_beveled_control_shades(
        out,
        pixel,
        &[
            layout.map_search,
            layout.map_filters[0],
            layout.map_filters[1],
        ],
        CHOOSE_MAP_CONTROL_SHADE,
        SHELL_PARENT_BACKGROUND_DEPTH,
    );
}

/// VERA: a wide page's darker grounds, `windows`, over its picture.
pub fn push_wide_shades(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    windows: &[RectPx],
) {
    let Some(pixel) = atlas.white_pixel else {
        return;
    };
    for &window in windows {
        out.push(crate::render::shell_paint::wide_list_shade(
            pixel,
            window,
            SHELL_PARENT_BACKGROUND_DEPTH,
        ));
    }
}

/// VERA: the same ground behind the wide chooser's headings and the author's
/// name, each as wide as its words.
pub fn push_wide_choose_map_text_shades(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    bit_font: &crate::render::bit_font::BitFont,
    controller: &DialogController,
    layout: &ChooseMapModalLayout,
) {
    use crate::ui::skirmish_shell::choose_map_page;
    let Some(pixel) = atlas.white_pixel else {
        return;
    };
    let factor = layout.scale.factor();
    for (text, rect, centred) in choose_map_page::shown_texts(controller, layout) {
        let lines = bit_font.wrap_layout(text, (rect.w as f32 / factor).max(1.0) as u32);
        let size = [lines.width, lines.height].map(|side| (side as f32 * factor).ceil() as i32);
        let window = choose_map_page::text_shade(rect, (size[0], size[1]), centred, layout.scale);
        out.push(crate::render::shell_paint::wide_list_shade(
            pixel,
            window,
            SHELL_PARENT_BACKGROUND_DEPTH,
        ));
    }
}

/// Only regular maps have a preview outline. A campaign with no emblem
/// leaves the monitor blank, including when a search has no matches.
pub fn push_choose_map_preview(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &ChooseMapModalLayout,
    modal: Option<&crate::ui::skirmish_shell::ChooseMapModalState>,
) {
    if let Some(modal) = modal.filter(|m| m.campaigns_selected()) {
        if let Some(index) = modal.highlighted_filtered_index
            && let Some(side) = modal.mission_row(index).and_then(|row| row.emblem)
            && let Some(Some(emblem)) = atlas.campaign_emblems.get(side.slot())
        {
            shell_paint::push_entry_fitted(
                out,
                *emblem,
                layout.preview,
                layout.scale,
                super::SHELL_CONTROL_DEPTH,
            );
        }
    } else {
        push_rect_outline(
            out,
            atlas,
            layout.preview,
            OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68,
            SHELL_DROPDOWN_DEPTH - 0.00012,
        );
    }
}

/// The empty backdrop `ShellMessageBox__Run` draws before its box
/// (`0x005D3514` -> `Shell__DrawEmptyBackdrop` `0x0052FEC0` ->
/// `0x0072E820`): the generic shell background and `RightPanel__Draw(0)`
/// (`0x0072E450`: top cap, tiles with every slot shuttered by SDBTNANM frame
/// 10, bottom cap, lower strip). The dialog behind does not show.
pub fn push_message_box_backdrop_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) {
    push_generic_shell_background_instances(out, atlas, layout);
    push_right_panel_base_instances(out, atlas, layout, true);
    push_lower_strip_instance(out, atlas, layout);
}

/// The generic shell background (MNSCRNS/MNSCRNL through SHELL.PAL): the
/// random-map dialog `0x105`'s and the empty backdrop's
/// (`0x0072AB49..0x0072AB7E`), also selected for the RA2 skirmish skin.
pub fn generic_shell_background_entry(
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) -> Option<SkirmishShellChromeEntry> {
    match generic_background_role(layout) {
        GenericBackgroundRole::Mnscrns640 => atlas.generic_background_640_mnscrns_shell,
        GenericBackgroundRole::MnscrnlLarge => atlas.generic_background_large_mnscrnl_shell,
    }
}

/// The offline Skirmish `0x102` backdrop selected by the atlas's shell style:
/// YR's Cooperative setup art, or the shared RA2 MNSCRN pair.
pub fn offline_setup_background_entry(
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) -> Option<SkirmishShellChromeEntry> {
    let (index, pane) = match generic_background_role(layout) {
        GenericBackgroundRole::Mnscrns640 => (0, [472.0, 448.0]),
        GenericBackgroundRole::MnscrnlLarge => (1, [632.0, 568.0]),
    };
    atlas
        .client_skirmish_background
        .map(|mut background| {
            // Fill the dialog's existing picture area. Center-crop the wide
            // client artwork so the backdrop keeps its proportions.
            let [width, height] = background.pixel_size;
            let ratio = (pane[0] / width).max(pane[1] / height);
            for (axis, shown) in [pane[0] / (width * ratio), pane[1] / (height * ratio)]
                .into_iter()
                .enumerate()
            {
                background.uv_origin[axis] += background.uv_size[axis] * (1.0 - shown) / 2.0;
                background.uv_size[axis] *= shown;
            }
            background.pixel_size = pane;
            background
        })
        .or(atlas.setup_backgrounds[index])
}

pub fn push_generic_shell_background_instances(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    layout: &SkirmishShellLayout,
) {
    if let Some(background) = generic_shell_background_entry(atlas, layout) {
        let (x, y) = common_shell_origin(layout);
        push_entry_grown(
            out,
            background,
            x,
            y,
            layout.scale,
            SHELL_PARENT_BACKGROUND_DEPTH,
        );
    } else {
        let fallback = shell_content_fallback_rect(layout);
        push_solid_rect(
            out,
            atlas,
            fallback,
            SHELL_MODAL_BG_RGB,
            SHELL_DROPDOWN_DEPTH - 0.00008,
        );
        push_rect_outline(
            out,
            atlas,
            fallback,
            OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68,
            SHELL_DROPDOWN_DEPTH - 0.00009,
        );
    }
}
