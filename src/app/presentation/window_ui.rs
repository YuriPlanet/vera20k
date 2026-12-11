//! The match's text at the window's own pixels.
//!
//! A zoomed match lays out its frame at the window's size divided by the
//! zoom. Its composition is drawn at the window's pixels, but the frame's
//! interface in it scales the frame's pixels (`render::upscale_pass`,
//! `docs/en/zoom-one-pass.md`), so text drawn there would show them enlarged;
//! an active-game menu's text would also grow with the Sidebar size. The
//! battlefield's screen-fixed text (the timers, the outcome text when its art
//! is missing, messages and chat, tooltips, Phobos's build description) is
//! laid out in the frame as ever, emitted for the window ([`TextRaster`])
//! with the boxes and frames behind it, and drawn here after the composition
//! went into the window ([`draw_battlefield`]), first the sidebar column's
//! own text when its copy would resample it (`sidebar_surface::column_text`).
//! An active-game menu's text and its open list come here the same way after
//! the menu's copy (`skirmish_shell_render::in_game_shell`). The software
//! cursor comes last, as gamemd draws the mouse.
//!
//! While the Surrender box is open, battlefield text stays underneath it
//! and the box's text is drawn here.
//!
//! The screenshot key's copy of the previous frame (`render::screenshot`)
//! takes this frame's draws here, all but the cursor's
//! ([`WindowUi::draw_screenshot_text`]). Outside a zoomed match, at the
//! Normal Sidebar size, the frame is the window and everything stays in it.

use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::sidebar_surface::{ColumnText, place_column_text};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::window_ui_surface::WindowPass;
use crate::render::batch::BatchTexture;
use crate::render::bit_font::TextRaster;
use crate::render::shell_text::{ScissorRect, TextRect};
use crate::ui::game_screen::GameScreen;

/// Where the sidebar column's text goes this frame (`sidebar_surface::place_column_text`).
pub(crate) fn sidebar_column_text(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> ColumnText {
    let input = &match_state.input;
    place_column_text(
        crate::app::presentation::sidebar_surface::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            &match_state.match_presentation.sidebar_layout_spec,
        ),
        [input.camera_x(), input.camera_y()],
        battlefield_raster(renderer, screen, match_state),
    )
}

/// The zoom's raster: a frame pixel, in the UI camera's units (its camera
/// included), at the window pixel the composition shows it on. `None`
/// outside a zoomed match.
pub(crate) fn zoom_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> Option<TextRaster> {
    let zoom = renderer.match_zoom_pass(screen)?.geometry();
    Some(TextRaster {
        scale: zoom.scale(),
        origin: [zoom.origin.0 as f32, zoom.origin.1 as f32],
        camera: [input.camera_x(), input.camera_y()],
    })
}

/// The raster the battlefield's screen-fixed text takes this frame: the
/// zoom's, unless the Surrender box is open over it.
pub(crate) fn battlefield_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
) -> Option<TextRaster> {
    use crate::ui::pause_menu::InGameMenuState;
    if match_state.match_presentation.in_game_menu == InGameMenuState::Surrender {
        return None;
    }
    zoom_raster(renderer, screen, &match_state.input)
}

/// The raster for a dialog drawn over the battlefield at frame pixels with
/// its camera at the origin: the Surrender box and the
/// software cursor over an active-game menu.
pub(crate) fn dialog_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> Option<TextRaster> {
    zoom_raster(renderer, screen, input).map(|raster| TextRaster {
        camera: [0.0; 2],
        ..raster
    })
}

/// The raster for an active-game menu, whose pixels are the Sidebar size's
/// (`sidebar`, copied into the frame at that size) or the frame's: a menu
/// pixel at the window pixel it shows on. `None` outside a match, where
/// menus paint at the window's size, or where that is the pixel itself.
pub(crate) fn shell_raster(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    sidebar: bool,
) -> Option<TextRaster> {
    if *screen != crate::ui::game_screen::GameScreen::InGame {
        return None;
    }
    let ((left, top), scale) = if sidebar {
        let frame = crate::app::presentation::sidebar_surface::sidebar_frame(
            platform,
            settings,
            renderer,
            screen,
            &presentation.sidebar_layout_spec,
        );
        (frame.layout_origin(), frame.scale())
    } else {
        ((0.0, 0.0), 1.0)
    };
    let (zoom, origin) = renderer
        .tactical_zoom(screen)
        .map_or((1.0, (0, 0)), |zoom| (zoom.scale(), zoom.origin));
    let raster = TextRaster {
        scale: scale * zoom,
        origin: [origin.0 as f32 + left * zoom, origin.1 as f32 + top * zoom],
        camera: [0.0; 2],
    };
    (raster != TextRaster::NATIVE).then_some(raster)
}

/// `(x, y, width, height)` in `raster`'s pixels, in the window's.
fn window_rect(raster: TextRaster, (x, y, width, height): (u32, u32, u32, u32)) -> ScissorRect {
    ScissorRect::of(
        TextRect {
            x: x as i32,
            y: y as i32,
            w: width,
            h: height,
        },
        raster,
    )
}

/// Draw the battlefield UI, surrender text and software cursor over the composed frame.
pub(crate) fn draw_battlefield(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    software_cursor: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
) {
    let Some(zoom) = zoom_raster(renderer, screen, &match_state.input) else {
        return;
    };
    let pool = &renderer.instance_pool;
    let white = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|overlay| overlay.white_texture());
    let atlas = renderer.bit_font.atlas();
    let frame = frame_rect(renderer, screen, &match_state.input);
    let layer = |pass: &mut WindowPass<'_>, texture: Option<&BatchTexture>, key, scissor| {
        if let (Some(texture), Some((buffer, count))) = (texture, pool.get(key)) {
            pass.draw(texture, buffer, count, scissor);
        }
    };
    let mut pass = renderer.window_ui.begin_pass(renderer, encoder, view);
    if battlefield_raster(renderer, screen, match_state).is_some() {
        use crate::app::presentation::sidebar_surface::{self, ColumnText};
        // The sidebar column's text, where its copy would resample it, over
        // the copy within the column; the timers keep to the
        // tactical view, so drawing them after it changes nothing.
        if let ColumnText::Window(_) =
            sidebar_column_text(platform, renderer, screen, match_state, settings)
        {
            let column = window_rect(
                zoom,
                crate::app::presentation::sidebar_surface::sidebar_frame(
                    platform,
                    settings,
                    renderer,
                    screen,
                    &match_state.match_presentation.sidebar_layout_spec,
                )
                .column(),
            );
            for key in sidebar_surface::TEXT_LAYERS {
                layer(&mut pass, Some(atlas), key, column);
            }
        }
        // The timers keep the tactical view's clip.
        let tactical = window_rect(
            zoom,
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                screen,
                &match_state.match_presentation.sidebar_layout_spec,
                settings,
            ),
        );
        layer(&mut pass, white, "super_timer_fill", tactical);
        layer(&mut pass, Some(atlas), "super_timer_text", tactical);
        for (texture, key) in [
            (Some(atlas), "outcome_text"),
            (white, "message_fill"),
            (Some(atlas), "message_text"),
            (white, "tooltip_fill"),
            (white, "tooltip_border"),
            (Some(atlas), "tooltip_text"),
            (white, "build_text_fill"),
            (Some(atlas), "build_text_text"),
        ] {
            layer(&mut pass, texture, key, frame);
        }
    }
    for (scissor, buffer) in renderer.window_ui.surrender_texts() {
        if let Some((buffer, count)) = buffer {
            pass.draw(atlas, buffer, *count, *scissor);
        }
    }
    if match_state.cheat_panel().admitted()
        && !match_state.match_presentation.in_game_menu.is_open()
    {
        layer(
            &mut pass,
            white,
            crate::app::cheat_panel::view::SOLID_POOL_KEY,
            frame,
        );
        layer(
            &mut pass,
            Some(atlas),
            crate::app::cheat_panel::view::TEXT_POOL_KEY,
            frame,
        );
    }
    if let (Some(texture), Some((buffer, count))) = (
        software_cursor.and_then(|draw| {
            crate::app::presentation::ui_overlays::software_cursor_texture(
                &match_state.match_presentation,
                draw,
            )
        }),
        pool.get("software_cursor"),
    ) {
        pass.draw_cursor(texture, buffer, count, frame);
    }
    let draws = pass.end();
    renderer.window_ui.keep(draws);
}

/// Upload the floating offline Cheat Panel's quads and glyphs into the shared
/// instance pool so both zoomed (`draw_battlefield`) and unzoomed
/// (`draw_cheat_panel_unzoomed`) window passes draw it before the cursor.
pub(crate) fn prepare_cheat_panel(renderer: &mut RendererState, match_state: &mut MatchState) -> bool {
    if match_state.match_presentation.in_game_menu.is_open() {
        return false;
    }
    crate::app::cheat_panel::view::upload_panel(
        match_state.cheat_panel_mut(),
        &renderer.gpu,
        &renderer.bit_font,
        &mut renderer.instance_pool,
    )
}

/// Draw the floating offline Cheat Panel directly onto the unzoomed window
/// target right before the software cursor.
pub(crate) fn draw_cheat_panel_unzoomed(
    renderer: &mut RendererState,
    match_state: &MatchState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) {
    if !match_state.cheat_panel().admitted()
        || match_state.match_presentation.in_game_menu.is_open()
    {
        return;
    }
    let white = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|overlay| overlay.white_texture());
    let atlas = renderer.bit_font.atlas();
    let pool = &renderer.instance_pool;
    let window_scissor = full_window_scissor(renderer);
    let mut pass = renderer.window_ui.begin_pass(renderer, encoder, view);
    if let (Some(texture), Some((buffer, count))) = (
        white,
        pool.get(crate::app::cheat_panel::view::SOLID_POOL_KEY),
    ) {
        pass.draw(texture, buffer, count, window_scissor);
    }
    if let Some((buffer, count)) = pool.get(crate::app::cheat_panel::view::TEXT_POOL_KEY) {
        pass.draw(atlas, buffer, count, window_scissor);
    }
    let draws = pass.end();
    renderer.window_ui.keep(draws);
}

fn full_window_scissor(renderer: &RendererState) -> ScissorRect {
    let config = renderer.gpu.config();
    ScissorRect::of(
        TextRect {
            x: 0,
            y: 0,
            w: config.width,
            h: config.height,
        },
        TextRaster::NATIVE,
    )
}

/// The frame's rect in the window, where a zoomed match shows it; the
/// window itself without a zoom.
pub(crate) fn frame_rect(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> ScissorRect {
    window_rect(
        dialog_raster(renderer, screen, input).unwrap_or(TextRaster::NATIVE),
        (
            0,
            0,
            renderer.window_chrome_width(screen),
            renderer.window_chrome_height(screen),
        ),
    )
}
