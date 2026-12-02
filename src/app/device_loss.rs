//! A lost graphics device. The desktop game closes and says why as it exits
//! (`App::close_after_graphics_loss`); the browser builds its graphics again
//! on a restored context or hands the match to the launcher
//! (`App::recover_graphics`).

/// What the process does about a lost graphics device.
#[derive(Default)]
pub(crate) struct DeviceLoss {
    /// A lost graphics device closed the game; the player hears it as the
    /// game exits (`App::close_after_graphics_loss`).
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    lost: Option<crate::app::system_dialog::GraphicsLost>,
    /// The browser's rebuild on a restored WebGL context.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    recovery: super::graphics_recovery::Recovery,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl DeviceLoss {
    /// The device is lost and the game closes; the report waits for exit.
    pub(crate) fn record(&mut self, lost: crate::app::system_dialog::GraphicsLost) {
        self.lost = Some(lost);
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.lost.is_some()
    }

    /// The report for the player, once, as the game exits.
    pub(crate) fn take_report(&mut self) -> Option<crate::app::system_dialog::GraphicsLost> {
        self.lost.take()
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl DeviceLoss {
    pub(super) fn recovery_mut(&mut self) -> &mut super::graphics_recovery::Recovery {
        &mut self.recovery
    }
}
