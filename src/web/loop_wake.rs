//! The event loop's wakes in a browser without `scheduler.postTask` (Safari).
//!
//! winit's web backend then makes a new `MessageChannel`, closure and timeout
//! for every `ControlFlow::Poll` and `WaitUntil` it applies, about 150 a second
//! in a match. Each is garbage at once, and WebKit puts off collecting a
//! page's garbage for gigabytes while the page holds a large buffer, which the
//! game's memory is: the tab grew by a third of a megabyte a second until iOS
//! killed it.
//!
//! [`PacedApp`] keeps the app's control flow as the app sets it, and hands
//! winit `Wait` in its place: the same wakes come from one channel (`Poll`)
//! and one timer (`WaitUntil`) that live as long as the page, through the
//! event loop proxy. The wake times are the ones winit would have used. With
//! `scheduler.postTask` (Chromium) winit's own wakes are kept.

use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

#[wasm_bindgen(module = "/src/web/loop_wake.js")]
extern "C" {
    #[wasm_bindgen(js_name = installLoopWake)]
    fn install_loop_wake(callback: &js_sys::Function);
    #[wasm_bindgen(js_name = loopWakeNow)]
    fn loop_wake_now();
    #[wasm_bindgen(js_name = loopWakeIn)]
    fn loop_wake_in(ms: f64);
    #[wasm_bindgen(js_name = loopSleep)]
    fn loop_sleep();
    #[wasm_bindgen(js_name = hasPostTask)]
    fn has_post_task() -> bool;
}

/// `App` with the page's own wakes in place of winit's, where they are needed.
pub(crate) struct PacedApp {
    app: crate::app::App,
    /// The control flow the app last set; winit holds `Wait` instead.
    flow: Option<ControlFlow>,
    /// Calls the event loop proxy; kept for the page's life.
    _wake: Option<Closure<dyn FnMut()>>,
}

impl PacedApp {
    pub(crate) fn new(app: crate::app::App) -> Self {
        let wake = (!has_post_task()).then(|| {
            let wake = Closure::<dyn FnMut()>::new(super::wake);
            install_loop_wake(wake.as_ref().unchecked_ref());
            wake
        });
        Self {
            app,
            flow: None,
            _wake: wake,
        }
    }

    /// Give the app back the control flow it set, as winit would hold it.
    fn restore(&self, event_loop: &ActiveEventLoop) {
        if let Some(flow) = self.flow {
            event_loop.set_control_flow(flow);
        }
    }

    /// Take the app's control flow and wake the loop as winit would have.
    fn take_over(&mut self, event_loop: &ActiveEventLoop) {
        if self._wake.is_none() {
            return;
        }
        let flow = event_loop.control_flow();
        self.flow = Some(flow);
        if event_loop.exiting() {
            loop_sleep();
            return;
        }
        match flow {
            ControlFlow::Wait => loop_sleep(),
            ControlFlow::Poll => loop_wake_now(),
            ControlFlow::WaitUntil(end) => {
                let delay = end.saturating_duration_since(crate::util::time::Instant::now());
                // Rounded up as winit does: never before `end`.
                let ms = (delay.as_nanos() as f64 / 1e6).ceil();
                if ms <= 0.0 {
                    loop_wake_now();
                } else {
                    loop_wake_in(ms);
                }
            }
        }
        event_loop.set_control_flow(ControlFlow::Wait);
    }
}

impl ApplicationHandler for PacedApp {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.restore(event_loop);
        self.app.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.app.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: ()) {
        self.app.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.app.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.app.about_to_wait(event_loop);
        self.take_over(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.app.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        loop_sleep();
        self.app.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.app.memory_warning(event_loop);
    }
}
