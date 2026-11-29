//! Hidden runs with no window at all: the Android map-picture helper.
//!
//! The desktop hidden runs live in a winit loop, and winit's Android backend
//! needs an activity. A service has none, so this module pumps the same
//! renderer by hand: one [`App`] with a headless platform, its offscreen GPU
//! context, and the picture session's own wake deadlines.

use anyhow::{Result, bail};

use crate::app::frame::FramePass;
use crate::app::initialize::{InitializationStep, WindowHost};
use crate::app::map_picture::MapPictureRequest;
use crate::app::{App, HeadlessRun};

impl App {
    /// Render one picture with no window, no audio and no player.
    ///
    /// Returns the run's outcome: `Ok` after the PNG is written, the session's
    /// error otherwise.
    pub(crate) fn run_map_picture_headless(request: MapPictureRequest) -> Result<()> {
        let mut app = App::new_map_picture(request);
        let size = app
            .hidden_run
            .as_ref()
            .map(|run| run.size())
            .unwrap_or((2048, 2048));
        let startup_options = app.startup_options;
        let step = App::initialize(
            WindowHost::Headless { size },
            Some(size),
            startup_options,
            false,
            None,
            false,
            None,
            None,
        )?;
        match step.finish_synchronously()? {
            InitializationStep::Ready(state, _events) => app.state = Some(*state),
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
        let run = HeadlessRun::new();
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
