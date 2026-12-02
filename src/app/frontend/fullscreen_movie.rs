//! Full-screen Bink playback reached from Movies & Credits: Play_Movie
//! `0x005BED40` with the shell arguments `(name, -1, 1, 1, 1, 0)`.
//!
//! Native order: the movie stem (name truncated at its first `.`) raises the
//! campaign movie unlock progress (`0x005C0640` -> `0x005FBF80`) before the
//! `.BIK` existence check; a missing file returns with no visible change.
//! Otherwise the mouse is hidden, the screen cleared to black, the theme and
//! other stream players paused (not stopped) and the Bink soundtrack played
//! at `VoiceVolume`. Frames are copied unscaled, centered in the client area
//! with the origin clamped at zero (`0x004328BD..0x00432A32`). VERA keeps
//! that copy at gamemd's own window sizes and scales the movie to fit any
//! other window, like the fitted shell ([`movie_rect`]). Only a bare
//! Escape release (`Keyboard::Get() == 0x081B`) aborts; other keys and mouse
//! buttons are consumed and ignored. Afterwards the screen is cleared again,
//! paused audio resumes, and the caller's dialog is recreated.

use anyhow::Result;

use crate::app::match_runtime::session::SessionMode;
use crate::app::movie_playback::MovieActivity;
use crate::app::movie_subtitles::{BAND_HEIGHT, BAND_WIDTH, SubtitleTrack, text_origin};
use crate::app::state::PlatformState;
use crate::render::batch::SpriteInstance;
use crate::render::bink_movie::BinkMovieSurface;
use crate::render::bit_font::BitFont;
use crate::render::native_surface_format::{ACTIVE_RETAIL_RGB565_PRESENTATION, RGB565};
use crate::render::shell_paint::{MOVIE_DEPTH, TEXT_DEPTH};
use crate::render::shell_text::{ScissorRect, ShellTextDraw, TextRect};
use crate::ui::shell::geom::ShellAlign;

/// `Init_Game` `0x0052C5E2..0x0052C5EE`: the logo Play_Movie plays on every
/// launch, before the startup splash (name `0x825F20`).
pub(crate) const STARTUP_LOGO_MOVIE: &str = "EA_WWLOGO";
/// `0x0052CB50` (called at `0x0052CA65`): the intro Play_Movie plays while
/// WinMain's `[Intro] Play=` bit `[0xA8E960] & 4` is set (name `0x82618C`).
pub(crate) const STARTUP_INTRO_MOVIE: &str = "A00_F00E";

/// The continuation owned by Play_Movie's caller.
pub(crate) enum MovieReturn {
    /// `Init_Game` presents the startup splash next (`0x0052C5F3`).
    StartupLogo,
    /// `0x0052CB50` draws the empty shell backdrop next; the main menu's
    /// first paint follows.
    StartupIntro,
    /// State `0xD` (Sneak Peeks) sets state 4: Movies & Credits `0x101`.
    MoviesAndCredits,
    /// State `0xE` stays in place: the movie list `0x129` reopens.
    MovieList,
    /// Start_Scenario683AB0 continues into ReadScenario after the selected
    /// Intro/Brief finishes, is skipped, is unavailable, or fails to decode.
    CampaignStart(Box<crate::app::loading::pump::LoadingRequest>),
    /// Basic.Action plays after ReadScenario, before tactical video mode and
    /// scenario timing begin (StartScenario683D9C..683DB6).
    CampaignLoaded(Box<crate::app::loading::init::MapLoadResult>),
    /// TAction10's5BF260 call returns to the same tactical world. The shared
    /// fullscreen owner holds media/audio; the screen gate stops new frames.
    RunningScenario,
    /// Victory685928 plays Basic.Win before its score/SkipScore destination.
    /// EOF, Escape, missing media and decode failure all resume that outcome.
    CampaignResult(Box<crate::app::match_runtime::scenario_exit::ScenarioExitDestination>),
    /// A won campaign mission's PostScore/PreMapSelect/FinalMovie
    /// (`0x00685928..0x006859E9`) continues its victory tail.
    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),
    /// A lost campaign mission's Lose movie (`0x00686073`) returns to the
    /// empty backdrop and the `TXT_TO_REPLAY` prompt.
    CampaignDefeat(Box<crate::app::campaign_defeat::CampaignDefeat>),
}

/// The name Play_Movie resolves: truncated at the first `.`.
pub(crate) fn movie_stem(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Native Bink copy origin: `(client - movie) / 2` per axis, clamped at 0.
/// An oversized movie is shown as its top-left crop; how retail's
/// `BinkCopyToBuffer@28` (no destination width) renders an 800-wide movie on
/// a 640-wide surface is not established.
pub(crate) fn movie_origin(screen_w: i32, screen_h: i32, movie_w: i32, movie_h: i32) -> (i32, i32) {
    (
        ((screen_w - movie_w) / 2).max(0),
        ((screen_h - movie_h) / 2).max(0),
    )
}

/// Where a full-screen movie is drawn, as window-pixel `[x, y, w, h]`.
///
/// At gamemd's own shell sizes this is the native unscaled copy
/// ([`movie_origin`]). Any other window gets the fitted shell
/// (`shell_layout::window_takes_fitted_shell`), and the movie follows it: one
/// uniform factor, the largest at which the movie still fits the window,
/// centred, with black bars on the spare sides. gamemd has no counterpart at
/// those sizes: its `StretchMovies` option only reaches the VQA branch of
/// Play_Movie `0x005BED40`, and every retail movie is a Bink file.
pub(crate) fn movie_rect(screen_w: i32, screen_h: i32, movie_w: i32, movie_h: i32) -> [i32; 4] {
    if !crate::app::frontend::shell_layout::window_takes_fitted_shell((
        screen_w as u32,
        screen_h as u32,
    )) {
        let (x, y) = movie_origin(screen_w, screen_h, movie_w, movie_h);
        return [x, y, movie_w, movie_h];
    }
    let factor = (screen_w as f32 / movie_w as f32).min(screen_h as f32 / movie_h as f32);
    let w = (movie_w as f32 * factor).round() as i32;
    let h = (movie_h as f32 * factor).round() as i32;
    [(screen_w - w) / 2, (screen_h - h) / 2, w, h]
}

impl MovieReturn {
    pub(crate) fn activity(&self, platform: &PlatformState, session: SessionMode) -> MovieActivity {
        match self {
            Self::StartupLogo | Self::StartupIntro | Self::MoviesAndCredits | Self::MovieList => {
                platform.focus.movie_activity(None)
            }
            _ => platform.focus.movie_activity(Some(session)),
        }
    }
}

pub(crate) struct FullscreenMovie {
    playback: crate::app::movie_playback::MoviePlayback,
    return_to: MovieReturn,
    /// `[VERA] MovieSubtitleOutline=`: dark stroke under movie subtitles.
    subtitle_outline: bool,
}

impl FullscreenMovie {
    pub(crate) fn new(
        surface: BinkMovieSurface,
        mixer: Option<&rodio::mixer::Mixer>,
        voice_volume: f32,
        subtitles: Option<SubtitleTrack>,
        return_to: MovieReturn,
        activity: MovieActivity,
        subtitle_outline: bool,
    ) -> Self {
        Self {
            playback: crate::app::movie_playback::MoviePlayback::new(
                surface,
                mixer,
                voice_volume,
                subtitles,
                activity,
            ),
            return_to,
            subtitle_outline,
        }
    }
    pub(crate) fn into_return(self) -> MovieReturn {
        self.return_to
    }
    pub(crate) fn return_to(&self) -> &MovieReturn {
        &self.return_to
    }
    pub(crate) fn sync_window(&mut self, platform: &PlatformState, session: SessionMode) {
        self.playback
            .set_activity(self.return_to.activity(platform, session));
    }
    pub(crate) fn step(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        voice_volume: f32,
    ) -> Result<bool> {
        self.playback.set_voice_volume(voice_volume);
        self.playback.step(gpu)
    }
    pub(crate) fn abort(&mut self) {
        self.playback.abort();
    }
    pub(crate) fn hold_at_frame_for_capture(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        target: usize,
    ) -> Result<()> {
        self.playback.hold_at_frame_for_capture(gpu, target)
    }
    pub(crate) fn displayed_frame(&self) -> usize {
        self.playback.displayed_frame()
    }
    pub(crate) fn surface(&self) -> &BinkMovieSurface {
        self.playback.surface()
    }
    pub(crate) fn instance(&self, screen_w: i32, screen_h: i32) -> SpriteInstance {
        let [x, y, w, h] = movie_rect(
            screen_w,
            screen_h,
            self.surface().width() as i32,
            self.surface().height() as i32,
        );
        SpriteInstance {
            position: [x as f32, y as f32],
            size: [w as f32, h as f32],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth: MOVIE_DEPTH,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        }
    }

    /// The shown subtitle's glyphs over the movie, scaled with it.
    /// `0x006C9D40` measures the text with the game font wrapped at the band
    /// width, aligns the whole block, and draws it in the cue's colour packed
    /// to 16 bits; `0x00433270` copies only the text's rectangle, clipped to
    /// the band, with packed colour 0 transparent. VERA widens that rectangle
    /// by [`SUBTITLE_MARGIN`] for bundled faces taller than the line.
    pub(crate) fn subtitle_text(
        &self,
        font: &BitFont,
        screen_w: i32,
        screen_h: i32,
    ) -> Vec<ShellTextDraw> {
        let Some(cue) = self.playback.shown_subtitle() else {
            return Vec::new();
        };
        let (movie_w, movie_h) = (
            self.surface().width() as i32,
            self.surface().height() as i32,
        );
        subtitle_draws(
            font,
            cue,
            movie_w,
            movie_h,
            screen_w,
            screen_h,
            self.subtitle_outline,
        )
    }
}

/// Movie pixels kept around a subtitle's measured text when it is copied.
/// Fallback CJK glyphs (Hangul especially) rise a few pixels above the line
/// box `wrap_layout` measures, so a scissor tight to that box cuts their top
/// rows off (issue 5381). The margin widens the copy rectangle; the band still
/// clamps it, so a cue can never spill outside the subtitle surface.
pub(crate) const SUBTITLE_MARGIN: i32 = 3;

/// Draw a movie subtitle cue into `ShellTextDraw`s sharing one scissor.
///
/// `outline` adds a dark 8-neighbour stroke under the coloured text, drawn in
/// movie-pixel offsets so it keeps its shape at any window scale. Retail
/// draws subtitles in one flat colour, so this is off unless a player opts in.
/// Splitting the colour and the stroke into separate draws lets the batch
/// renderer lay them in order (stroke first, colour last) inside the one clip.
///
/// Returns an empty vector when the cue has no text, packs to transparent, or
/// lands entirely outside the band.
pub(crate) fn subtitle_draws(
    font: &BitFont,
    cue: &crate::app::movie_subtitles::Subtitle,
    movie_w: i32,
    movie_h: i32,
    screen_w: i32,
    screen_h: i32,
    outline: bool,
) -> Vec<ShellTextDraw> {
    subtitle_draws_ex(
        font,
        cue,
        movie_w,
        movie_h,
        screen_w,
        screen_h,
        outline,
        SUBTITLE_MARGIN,
    )
}

/// `subtitle_draws` with an explicit copy margin. The preview tool passes 0
/// to show the pre-fix tight scissor beside the widened one (issue 5381).
pub(crate) fn subtitle_draws_ex(
    font: &BitFont,
    cue: &crate::app::movie_subtitles::Subtitle,
    movie_w: i32,
    movie_h: i32,
    screen_w: i32,
    screen_h: i32,
    outline: bool,
    margin: i32,
) -> Vec<ShellTextDraw> {
    let Some(text) = cue.text.as_deref() else {
        return Vec::new();
    };
    if text.is_empty() || RGB565.pack_rgb8(cue.rgb()) == 0 {
        return Vec::new();
    }
    let [movie_x, movie_y, scaled_w, _] = movie_rect(screen_w, screen_h, movie_w, movie_h);
    if scaled_w <= 0 {
        return Vec::new();
    }
    let scale = scaled_w as f32 / movie_w as f32;
    let layout = font.wrap_layout(text, BAND_WIDTH as u32);
    let [x, y] = text_origin(
        cue,
        layout.width as i32,
        font.cell_height() as i32,
        movie_w,
        movie_h,
    );
    // The copied rectangle: the measured text inside the band, widened so
    // glyphs taller than the measured line keep their top rows. On screen.
    let band = [(movie_w - BAND_WIDTH) / 2, movie_h - BAND_HEIGHT];
    let left = (x - margin).max(band[0]);
    let top = (y - margin).max(band[1]);
    let right = (x + layout.width as i32 + margin).min(band[0] + BAND_WIDTH);
    let bottom = (y + layout.height as i32 + margin).min(band[1] + BAND_HEIGHT);
    let to_screen = |value: i32, origin: i32, limit: i32| {
        (origin + (value as f32 * scale).round() as i32).clamp(0, limit)
    };
    let [x0, y0] = [
        to_screen(left, movie_x, screen_w),
        to_screen(top, movie_y, screen_h),
    ];
    let [x1, y1] = [
        to_screen(right, movie_x, screen_w),
        to_screen(bottom, movie_y, screen_h),
    ];
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }
    let scissor = || ScissorRect {
        x: x0 as u32,
        y: y0 as u32,
        w: (x1 - x0) as u32,
        h: (y1 - y0) as u32,
    };
    let rect = TextRect {
        x: (x as f32 * scale) as i32,
        y: (y as f32 * scale) as i32,
        w: (BAND_WIDTH as f32 * scale) as u32,
        h: (BAND_HEIGHT as f32 * scale) as u32,
    };
    let cam = [movie_x as f32, movie_y as f32];
    let mut draws = Vec::with_capacity(if outline { 9 } else { 1 });
    if outline {
        // The eight neighbours of a movie pixel, centre excluded. The stroke
        // goes down first; the coloured pass overwrites the centre, leaving
        // one movie pixel of dark outline all round.
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let mut draw = crate::render::shell_text::draw_in_rect_scaled(
                    font,
                    text,
                    TextRect {
                        x: rect.x + (dx as f32 * scale).round() as i32,
                        y: rect.y + (dy as f32 * scale).round() as i32,
                        ..rect
                    },
                    [0.0, 0.0, 0.0],
                    ShellAlign::NONE,
                    cam,
                    TEXT_DEPTH,
                    scale,
                );
                draw.scissor = scissor();
                draws.push(draw);
            }
        }
    }
    let [r, g, b, _] = ACTIVE_RETAIL_RGB565_PRESENTATION.quantize_rgba8([
        cue.rgb()[0],
        cue.rgb()[1],
        cue.rgb()[2],
        255,
    ]);
    let mut draw = crate::render::shell_text::draw_in_rect_scaled(
        font,
        text,
        rect,
        [r, g, b].map(|channel| f32::from(channel) / 255.0),
        ShellAlign::NONE,
        cam,
        TEXT_DEPTH,
        scale,
    );
    draw.scissor = scissor();
    draws.push(draw);
    draws
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn origin_centers_movies_and_clamps_negative_offsets() {
        // 800x600 movies fill 800x600 and center at 1024x768; the negative
        // 640x480 origin is clamped (the retail result there is unverified).
        assert_eq!(movie_origin(800, 600, 800, 600), (0, 0));
        assert_eq!(movie_origin(1024, 768, 800, 600), (112, 84));
        assert_eq!(movie_origin(640, 480, 800, 600), (0, 0));
        assert_eq!(movie_origin(1280, 1024, 800, 600), (240, 212));
    }

    #[test]
    fn retail_windows_keep_the_native_unscaled_copy() {
        // YR 800x600 and RA2 640x480 movies at gamemd's two shell sizes.
        assert_eq!(movie_rect(800, 600, 800, 600), [0, 0, 800, 600]);
        assert_eq!(movie_rect(800, 600, 640, 480), [80, 60, 640, 480]);
        assert_eq!(movie_rect(640, 480, 640, 480), [0, 0, 640, 480]);
        assert_eq!(movie_rect(640, 480, 800, 600), [0, 0, 800, 600]);
    }

    #[test]
    fn other_windows_fit_the_movie_at_its_own_shape() {
        // Widescreen: full height, black bars left and right.
        assert_eq!(movie_rect(1920, 1080, 800, 600), [240, 0, 1440, 1080]);
        assert_eq!(movie_rect(1920, 1080, 640, 480), [240, 0, 1440, 1080]);
        assert_eq!(movie_rect(2880, 1800, 800, 600), [240, 0, 2400, 1800]);
        // Taller than 4:3: full width, bars above and below.
        assert_eq!(movie_rect(1280, 1024, 800, 600), [0, 32, 1280, 960]);
        // Exactly 4:3 fills the window; smaller windows shrink the movie.
        assert_eq!(movie_rect(1024, 768, 800, 600), [0, 0, 1024, 768]);
        assert_eq!(movie_rect(400, 300, 800, 600), [0, 0, 400, 300]);
    }

    fn cue(text: &str) -> crate::app::movie_subtitles::Subtitle {
        crate::app::movie_subtitles::Subtitle {
            text: Some(text.to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn subtitle_scissor_keeps_margin_inside_the_band() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let (movie_w, movie_h, screen_w, screen_h) = (800, 600, 800, 600);
        let draws = subtitle_draws(
            &font,
            &cue("ABC"),
            movie_w,
            movie_h,
            screen_w,
            screen_h,
            false,
        );
        assert_eq!(draws.len(), 1, "one flat-colour pass with no outline");
        let clip = draws[0].scissor;
        // At 1:1 the clip is the measured text plus SUBTITLE_MARGIN on every
        // side, clamped to the 640x255 band centred at the movie's bottom.
        let band = [(movie_w - BAND_WIDTH) / 2, movie_h - BAND_HEIGHT];
        let layout = font.wrap_layout("ABC", BAND_WIDTH as u32);
        let [x, y] = text_origin(
            &cue("ABC"),
            layout.width as i32,
            font.cell_height() as i32,
            movie_w,
            movie_h,
        );
        assert!(clip.x <= (x.max(band[0])) as u32, "left edge has margin");
        assert!(
            (clip.x + clip.w) as i32 >= ((x + layout.width as i32).min(band[0] + BAND_WIDTH)),
            "right edge has margin"
        );
        assert!(
            clip.y <= y.max(band[1]) as u32,
            "top edge keeps CJK ascenders"
        );
        assert!(
            clip.y >= band[1] as u32 && (clip.y + clip.h) <= (band[1] + BAND_HEIGHT) as u32,
            "clip never leaves the subtitle band"
        );
    }

    #[test]
    fn outline_adds_eight_dark_passes_below_the_coloured_one() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let draws = subtitle_draws(&font, &cue("ABC"), 800, 600, 800, 600, true);
        assert_eq!(draws.len(), 9, "eight neighbours plus the coloured text");
        let clip = draws[0].scissor;
        assert!(
            draws.iter().all(|draw| draw.scissor.x == clip.x
                && draw.scissor.y == clip.y
                && draw.scissor.w == clip.w
                && draw.scissor.h == clip.h),
            "stroke and colour share the one widened scissor"
        );
        // The last pass is the cue colour on top of the stroke.
        let last = draws.last().unwrap();
        assert!(
            last.instances
                .iter()
                .any(|sprite| sprite.tint != [0.0, 0.0, 0.0]),
            "coloured pass is not black"
        );
        assert!(
            draws[..8].iter().all(|draw| draw
                .instances
                .iter()
                .all(|sprite| sprite.tint == [0.0, 0.0, 0.0])),
            "all stroke passes are black"
        );
    }

    #[test]
    fn transparent_or_textless_cues_draw_nothing() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        assert!(subtitle_draws(&font, &cue(""), 800, 600, 800, 600, false).is_empty());
        let transparent = crate::app::movie_subtitles::Subtitle {
            color: 0,
            ..cue("ABC")
        };
        assert!(subtitle_draws(&font, &transparent, 800, 600, 800, 600, true).is_empty());
    }
}
