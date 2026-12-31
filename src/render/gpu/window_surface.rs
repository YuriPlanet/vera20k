//! A live window can temporarily have no usable swapchain. Keep that distinct
//! from a suspended Android window, which must wait for an explicit resume.

use anyhow::{Result, bail};
use wgpu::CurrentSurfaceTexture as Frame;

use crate::util::time::{Duration, Instant};

pub(super) enum WindowSurface<S = wgpu::Surface<'static>> {
    Ready(S),
    RetryAt(Instant),
}

impl<S> WindowSurface<S> {
    /// Drop the broken surface before creating another for the same window.
    /// While the driver refuses replacements, let the frame loop keep running
    /// without asking for a new swapchain on every redraw.
    fn defer(&mut self, error: &anyhow::Error) {
        let delay = if matches!(self, Self::Ready(_)) {
            log::warn!("Window surface unavailable, will recreate it: {error:#}");
            Duration::from_millis(100)
        } else {
            log::debug!("Window surface still unavailable: {error:#}");
            Duration::from_secs(1)
        };
        *self = Self::RetryAt(Instant::now() + delay);
    }

    /// A resize or a VSync change updates the desired configuration even
    /// during recovery. The replacement will use the latest one.
    pub(super) fn reconfigure(&mut self, configure: impl FnOnce(&S) -> Result<()>) {
        if let Self::Ready(surface) = self
            && let Err(error) = configure(surface)
        {
            self.defer(&error);
        }
    }

    /// At most one recovery per redraw. A failed configure can leave wgpu's
    /// surface unconfigured even though get_configuration() still returns a
    /// size. Never acquire from it again.
    pub(super) fn acquire(
        &mut self,
        create: impl FnOnce() -> Result<S>,
        configure: impl FnOnce(&S) -> Result<()>,
        mut acquire: impl FnMut(&S) -> Frame,
    ) -> Result<Option<wgpu::SurfaceTexture>> {
        match self {
            Self::Ready(surface) => match acquire(surface) {
                Frame::Success(frame) => return Ok(Some(frame)),
                Frame::Timeout | Frame::Occluded => return Ok(None),
                Frame::Validation => bail!("surface acquisition validation failed"),
                Frame::Suboptimal(frame) => drop(frame),
                Frame::Outdated => {}
                Frame::Lost => {
                    log::warn!("Window surface lost, recreating it");
                    *self = Self::RetryAt(Instant::now());
                }
            },
            Self::RetryAt(at) if Instant::now() < *at => return Ok(None),
            Self::RetryAt(_) => {}
        }

        match self {
            Self::Ready(_) => self.reconfigure(configure),
            Self::RetryAt(_) => {
                let replacement = create().and_then(|surface| {
                    configure(&surface)?;
                    Ok(surface)
                });
                match replacement {
                    Ok(surface) => {
                        log::info!("Recreated window surface");
                        *self = Self::Ready(surface);
                    }
                    Err(error) => self.defer(&error),
                }
            }
        }

        let Self::Ready(surface) = self else {
            return Ok(None);
        };
        match acquire(surface) {
            Frame::Success(frame) | Frame::Suboptimal(frame) => Ok(Some(frame)),
            Frame::Timeout | Frame::Occluded | Frame::Outdated => Ok(None),
            Frame::Lost => {
                self.defer(&anyhow::anyhow!("surface still lost after recovery"));
                Ok(None)
            }
            Frame::Validation => bail!("surface acquisition validation failed"),
        }
    }
}

pub(super) fn configure_surface(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> Result<()> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        checked_configure(device, || surface.configure(device, config))
    }
    // A browser error scope resolves asynchronously on the JS event loop.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        surface.configure(device, config);
        Ok(())
    }
}

/// Native wgpu reports a rejected swapchain through the configuring thread's
/// validation scope. Catch only that call and keep all other GPU errors under
/// the normal device-loss and fatal error handlers.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn checked_configure(device: &wgpu::Device, configure: impl FnOnce()) -> Result<()> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    configure();
    let error = super::block_on(scope.pop());
    if super::lost_device().is_some() {
        bail!("graphics device lost during surface configuration");
    }
    if let Some(error) = error {
        if invalid_surface(&error) {
            return Err(error.into());
        }
        super::fatal_gpu_error(error, Some(device));
    }
    Ok(())
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn invalid_surface(error: &wgpu::Error) -> bool {
    use std::error::Error;
    use wgpu::wgc::present::ConfigureSurfaceError;

    std::iter::successors(error.source(), |cause| (*cause).source()).any(|cause| {
        matches!(
            cause.downcast_ref::<ConfigureSurfaceError>(),
            Some(ConfigureSurfaceError::InvalidSurface)
        )
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn timeout_and_occlusion_skip_without_recovery() {
        for frame in [Frame::Timeout, Frame::Occluded] {
            let mut surface = WindowSurface::Ready(());
            let mut answer = Some(frame);
            let outcome = surface.acquire(
                || panic!("unexpected recreation"),
                |_| panic!("unexpected reconfiguration"),
                |_| answer.take().unwrap(),
            );
            assert!(outcome.unwrap().is_none());
            assert!(answer.is_none());
        }
    }

    #[test]
    fn stale_swapchain_reconfigures_once_and_skips_if_still_stale() {
        let mut surface = WindowSurface::Ready(());
        let mut requests = 0;
        let mut configurations = 0;
        let outcome = surface.acquire(
            || panic!("unexpected recreation"),
            |_| {
                configurations += 1;
                Ok(())
            },
            |_| {
                requests += 1;
                Frame::Outdated
            },
        );
        assert!(outcome.unwrap().is_none());
        assert_eq!((requests, configurations), (2, 1));
    }

    fn make_retry_due(surface: &mut WindowSurface<u32>) {
        let WindowSurface::RetryAt(at) = surface else {
            panic!("must discard unusable surface");
        };
        *at = Instant::now();
    }

    #[test]
    fn failed_reset_drops_the_surface_and_only_acquires_a_configured_replacement() {
        let mut surface = WindowSurface::Ready(1);
        let mut requests = Vec::new();
        let outcome = surface.acquire(
            || panic!("no second reset on the same redraw"),
            |_| bail!("invalid surface"),
            |s| {
                requests.push(*s);
                Frame::Outdated
            },
        );
        assert!(outcome.unwrap().is_none());
        assert_eq!(requests, [1]);

        // A resize during the wait must not touch the failed swapchain.
        surface.reconfigure(|_| panic!("reused an unconfigured surface"));
        make_retry_due(&mut surface);
        let outcome = surface.acquire(
            || Ok(2),
            |_| bail!("replacement also refused"),
            |_| panic!("acquired a failed replacement"),
        );
        assert!(outcome.unwrap().is_none());

        make_retry_due(&mut surface);
        let mut configured = false;
        let outcome = surface.acquire(
            || Ok(3),
            |s| {
                assert_eq!(*s, 3);
                configured = true;
                Ok(())
            },
            |s| {
                requests.push(*s);
                Frame::Timeout
            },
        );
        assert!(outcome.unwrap().is_none());
        assert!(configured);
        assert_eq!(requests, [1, 3]);
        assert!(matches!(surface, WindowSurface::Ready(3)));
    }

    #[test]
    fn retry_waits_without_touching_the_driver_then_tolerates_creation_failure() {
        let mut surface = WindowSurface::RetryAt(Instant::now() + Duration::from_secs(60));
        assert!(
            surface
                .acquire(
                    || panic!("too early"),
                    |_| panic!("no surface"),
                    |_| panic!("no surface"),
                )
                .unwrap()
                .is_none()
        );
        make_retry_due(&mut surface);
        assert!(
            surface
                .acquire(
                    || bail!("window not ready"),
                    |_| panic!("creation failed"),
                    |_| panic!("creation failed"),
                )
                .unwrap()
                .is_none()
        );
        assert!(matches!(surface, WindowSurface::RetryAt(_)));
    }

    #[test]
    fn loss_releases_the_window_before_recreating_and_a_second_loss_waits() {
        let old = Rc::new(());
        let weak = Rc::downgrade(&old);
        let mut surface = WindowSurface::Ready(old);
        let mut requests = 0;
        let outcome = surface.acquire(
            || {
                assert!(weak.upgrade().is_none());
                Ok(Rc::new(()))
            },
            |_| Ok(()),
            |_| {
                requests += 1;
                Frame::Lost
            },
        );
        assert!(outcome.unwrap().is_none());
        assert_eq!(requests, 2);
        assert!(matches!(surface, WindowSurface::RetryAt(_)));
    }

    #[test]
    fn acquisition_validation_is_still_an_error() {
        let mut surface = WindowSurface::Ready(());
        let result = surface.acquire(
            || panic!("unexpected recreation"),
            |_| panic!("unexpected reconfiguration"),
            |_| Frame::Validation,
        );
        assert!(result.is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn only_the_typed_invalid_surface_error_is_recoverable() {
        use wgpu::wgc::present::ConfigureSurfaceError;
        let error = |cause: ConfigureSurfaceError| wgpu::Error::Validation {
            source: Box::new(wgpu::wgc::error::ContextError {
                fn_ident: "Surface::configure",
                source: Box::new(cause),
                label: String::new(),
            }),
            description: "Invalid surface".into(),
        };
        assert!(invalid_surface(&error(
            ConfigureSurfaceError::InvalidSurface
        )));
        assert!(!invalid_surface(&error(ConfigureSurfaceError::ZeroArea)));
        assert!(!invalid_surface(&error(
            ConfigureSurfaceError::PreviousOutputExists
        )));
    }

    /// Inject the driver's error through the same native wgpu entry point as
    /// Surface::configure. An uncaptured validation error would panic here.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn native_invalid_surface_is_scoped_and_the_device_stays_usable() {
        use super::super::block_on;
        use wgpu::wgc::present::ConfigureSurfaceError;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, _queue) = block_on(adapter.request_device(&Default::default())).unwrap();
        let core = device.as_core().unwrap();
        let mut surface = WindowSurface::Ready(1);
        surface.reconfigure(|_| {
            checked_configure(&device, || {
                core.handle_error_nolabel(
                    ConfigureSurfaceError::InvalidSurface,
                    "Surface::configure",
                );
            })
        });
        make_retry_due(&mut surface);
        let result = surface.acquire(
            || Ok(2),
            |_| checked_configure(&device, || {}),
            |s| {
                assert_eq!(*s, 2);
                Frame::Occluded
            },
        );
        assert!(result.unwrap().is_none());
        assert!(matches!(surface, WindowSurface::Ready(2)));
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        core.handle_error_nolabel(ConfigureSurfaceError::ZeroArea, "Surface::configure");
        let error = block_on(scope.pop()).expect("the recovery scope must be closed");
        assert!(!invalid_surface(&error));
    }
}
