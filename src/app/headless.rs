//! Hidden runs with no window at all: the Android map-picture helper.
//!
//! The desktop hidden runs live in a winit loop, and winit's Android backend
//! needs an activity. A service has none, so this module pumps the same
//! renderer by hand: one [`App`] with a headless platform, its offscreen GPU
//! context, and the picture session's own wake deadlines.

use std::ffi::OsString;
use std::path::Path;

use anyhow::{Result, bail};
use winit::event_loop::ActiveEventLoop;

use crate::app::App;
use crate::app::frame::FramePass;
use crate::app::initialize::{InitializationStep, WindowHost};
use crate::app::map_picture::{self, MapPictureRequest};
use crate::app::mods::ModSwitch;

/// What a frame render may ask of the run driving it. The game runs on winit's
/// event loop; a hidden run in an Android service has none, and its frames are
/// pumped by hand.
pub(crate) trait RunHost {
    fn exit(&self);
    /// The winit event loop, where this host has one.
    fn event_loop(&self) -> Option<&ActiveEventLoop>;
}

impl RunHost for ActiveEventLoop {
    fn exit(&self) {
        ActiveEventLoop::exit(self);
    }

    fn event_loop(&self) -> Option<&ActiveEventLoop> {
        Some(self)
    }
}

/// A hidden run's host: no event loop, and an exit the pump observes itself.
struct HeadlessRun;

impl RunHost for HeadlessRun {
    fn exit(&self) {}

    fn event_loop(&self) -> Option<&ActiveEventLoop> {
        None
    }
}

/// Android: the `:mappic` service's run. Draw the
/// picture the menus asked for (`map_picture::start_helper`), in their mod
/// and edition, as a desktop run started with the same arguments would.
///
/// The service has no activity, so winit has no window to build: this runs the
/// same renderer into an offscreen frame and writes the same PNG.
#[cfg_attr(
    not(target_os = "android"),
    expect(
        dead_code,
        reason = "only the Android map-picture helper runs without a window"
    )
)]
pub fn run_map_picture_helper() -> Result<()> {
    // This process draws only GAME.FNT start markers. Leave the UI fonts
    // compressed for the entire run, including during atlas construction.
    #[cfg(target_os = "android")]
    crate::render::text_engine::fonts::use_map_picture_fonts();
    map_picture::hold_helper_lock();
    map_picture::watch_lifetime();
    let args = map_picture::take_request_file(Path::new(map_picture::HELPER_REQUEST))?;
    // What the desktop's `main` and `entry::run` do with a run's arguments:
    // the edition before any configuration loads, then the mod.
    let refs: Vec<_> = args.iter().map(OsString::as_os_str).collect();
    crate::util::ra2_launch::configure(&refs);
    let (mod_switch, args) = crate::app::mods::take_switch(args)?;
    let mut request = map_picture::parse_args(args)?;
    let mod_switch = request.take_mod_switch(mod_switch)?;
    log::info!("The map-picture helper draws {}", request.map());
    App::run_map_picture_headless(request, mod_switch)
}

impl App {
    /// Render one picture with no window, no audio and no player.
    ///
    /// Returns the run's outcome: `Ok` after the PNG is written, the session's
    /// error otherwise.
    fn run_map_picture_headless(
        request: MapPictureRequest,
        mod_switch: Option<ModSwitch>,
    ) -> Result<()> {
        let mut app = App::new_map_picture(request);
        app.set_launch_choices(mod_switch, None);
        let size = app
            .hidden_run
            .as_ref()
            .map(|run| run.size())
            .unwrap_or((2048, 2048));
        let startup_options = app.startup_options;
        let step = App::initialize(
            WindowHost::Headless { size },
            Some(size),
            true,
            startup_options,
            false,
            None,
            None,
            false,
            app.mod_switch.as_ref(),
            None,
            None,
            None,
            None,
        )?;
        match step.finish_synchronously()? {
            InitializationStep::Ready(state, _events, deferred) => {
                let mut state = state;
                if let Some(deferred) = deferred {
                    deferred.finish(&mut state);
                }
                app.canonical_dummy_guard = Some(
                    state
                        .process_assets
                        .shared_cell_dummy
                        .guard_canonical_writes(),
                );
                app.state = Some(*state);
            }
            InitializationStep::Pending(_) => {
                bail!("headless initialization stayed pending");
            }
        }
        if let (Some(state), Some(session)) = (app.state.as_mut(), app.hidden_run.as_mut())
            && let Err(error) = session.prepare_state(&mut *state)
        {
            session.fail(format!("{} could not start: {error:#}", session.name()));
            let _ = session.take_outcome();
            return Err(error);
        }
        app.pump_hidden_picture()
    }

    /// Draw frames until the hidden run finishes, sleeping to its next wake.
    fn pump_hidden_picture(&mut self) -> Result<()> {
        let run = HeadlessRun;
        loop {
            let failed = {
                let Some(state) = self.state.as_mut() else {
                    bail!("headless run has no state");
                };
                let Some(session) = self.hidden_run.as_mut() else {
                    bail!("headless run has no session");
                };
                match Self::render_frame(state, &run, None, Some(session), FramePass::Draw) {
                    Ok(_) => None,
                    Err(error) => Some(error),
                }
            };
            if let Some(error) = failed {
                if let Some(session) = self.hidden_run.as_mut() {
                    session.fail(format!("map picture render failed: {error:#}"));
                }
                return Err(error);
            }
            let Some(session) = self.hidden_run.as_ref() else {
                break;
            };
            if session.is_finished() {
                break;
            }
            let deadline = session.next_wake_deadline();
            let now = crate::util::time::Instant::now();
            if deadline > now {
                std::thread::sleep(deadline.saturating_duration_since(now));
            }
        }
        self.hidden_run
            .as_mut()
            .map_or(Ok(()), |session| session.take_outcome())
    }
}
