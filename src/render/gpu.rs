//! wgpu device, queue, and surface initialization.
//!
//! GpuContext is created once during app startup and lives for the entire session.
//! It holds all the wgpu state needed for rendering. Other render modules
//! (sprite.rs, terrain.rs, etc.) borrow device/queue from here.
//!
//! ## Why block_on?
//! wgpu's initialization is async (request_adapter, request_device), but winit's
//! ApplicationHandler::resumed() is sync. [`block_on`] bridges this gap.
//!
//! ## Why Arc<Window>?
//! wgpu::Surface requires the window to live as long as the surface ('static lifetime).
//! Wrapping Window in Arc satisfies this because Arc provides 'static ownership.
//!
//! ## Dependency rules
//! - gpu.rs is part of render/ — see render/mod.rs for dependency rules.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context as TaskContext, Poll, Wake, Waker};

use anyhow::{Context, Result, bail};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

#[path = "web_present.rs"]
mod web_present;
mod window_surface;
use window_surface::{WindowSurface, configure_surface};

/// Largest 2D texture edge the renderer will ask for.
///
/// Atlases are packed against the requested limit, so this is the real ceiling on how
/// many pre-rendered sprites fit. 16384 is what current desktop GPUs offer; asking for
/// more would fail on hardware that could otherwise run the game, and the request is
/// clamped to the adapter's own maximum anyway.
pub const MAX_USEFUL_TEXTURE_DIM: u32 = 16_384;

/// The edge asked for instead on a Windows or Linux GPU that draws from the
/// system's memory (`DeviceType::IntegratedGpu`, and the processor itself).
/// That memory is shared with the game and the system, and a driver short of
/// it removes the device: an Intel HD 620 lost its DirectX 12 device seconds
/// into a match whose sprite atlas was one 11721x11968 page, 134 MiB of
/// palette indices. At 8192 a page is 64 MiB at most and the atlases pack into
/// more pages. Shroud switches to screen-sized sampling when its world
/// extent exceeds the requested limit. Apple's unified memory is the
/// GPU's own, so Metal keeps [`MAX_USEFUL_TEXTURE_DIM`].
pub const SHARED_MEMORY_TEXTURE_DIM: u32 = 8_192;

/// A shader module built without naga's loop counter. naga wraps every loop
/// in a countdown from `u32::MAX` so a driver never meets an endless loop,
/// at a cost in every iteration; the shaders built here loop only over
/// counts the CPU already caps. A combat light replays at most `PASS_LIGHTS`
/// earlier lights (`combat_light`), a terrain edit at most one window of
/// commands and as many shadow halves (`terrain_batch::WINDOW`), a translucent
/// SHP shifts four 32-bit earlier masks down to zero (`terrain_translucent`),
/// and a scaled copy covers at most the frame pixels one window pixel spans,
/// bounded by the zoom range (`scaled_copy`). The bounds and integer-division
/// checks stay on. Unmeasured on the integrated GPUs it is for; this Mac draws
/// no scene with lights and edits in the background.
///
/// # Safety
///
/// Every loop in `desc` terminates for every input the CPU sends.
pub fn bounded_loop_module(
    device: &wgpu::Device,
    desc: wgpu::ShaderModuleDescriptor<'_>,
) -> wgpu::ShaderModule {
    let checks = wgpu::ShaderRuntimeChecks {
        force_loop_bounding: false,
        ..wgpu::ShaderRuntimeChecks::checked()
    };
    // SAFETY: the callers' loops are bounded by counts the CPU clamps, as the
    // documentation above lists.
    unsafe { device.create_shader_module_trusted(desc, checks) }
}

/// Whether a 2D texture of `size` fits the device's limit, which is what
/// [`requested_texture_dim`] asked for: 16384 on most desktop cards, 8192 on
/// shared-memory chips, 4096 or less on old and WebGL devices. wgpu fails
/// validation on a larger one, and this game treats that as fatal, so an
/// atlas sized from a map's, mod's or theater's data asks here first and
/// refuses, clamps or leaves pieces out with a word in the log.
pub fn texture_fits(device: &wgpu::Device, size: [u32; 2]) -> bool {
    let limit = device.limits().max_texture_dimension_2d;
    size[0] <= limit && size[1] <= limit
}

/// A GPU that draws from the system's memory outside Metal: a Windows or
/// Linux integrated chip, or the processor itself. Its texture pages are
/// smaller ([`requested_texture_dim`]), its command buffers shorter
/// (`terrain_submission`), and its first match frames are timed for the log.
pub fn shared_memory_graphics(backend: wgpu::Backend, device_type: wgpu::DeviceType) -> bool {
    matches!(
        device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
    ) && backend != wgpu::Backend::Metal
}

/// The 2D texture edge this device is asked for: what the adapter offers, up
/// to [`MAX_USEFUL_TEXTURE_DIM`], or [`SHARED_MEMORY_TEXTURE_DIM`] on a GPU
/// that draws from the system's memory outside Metal.
pub fn requested_texture_dim(
    backend: wgpu::Backend,
    device_type: wgpu::DeviceType,
    adapter_max: u32,
) -> u32 {
    let useful = if shared_memory_graphics(backend, device_type) {
        SHARED_MEMORY_TEXTURE_DIM
    } else {
        MAX_USEFUL_TEXTURE_DIM
    };
    adapter_max.min(useful)
}

/// True on an OpenGL device: the browser's WebGL2 fallback or the desktop's
/// OpenGL compatibility mode, both requested without storage buffers or
/// compute (`request_device`), and without reinterpreting texture views. A
/// Metal device whose shader compiler refused storage arrays is requested
/// the same way (`storage_array_refusal`). Renderers that use those select
/// render-target equivalents there; every other device, whose limits include
/// storage buffers, keeps its ordinary path.
pub fn webgl_fallback(device: &wgpu::Device) -> bool {
    // Tests can run the fallback's passes on a native device, where the GPU
    // goldens check them against the storage/compute paths they replace.
    #[cfg(all(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    {
        let _ = device;
        std::env::var_os("VERA20K_TEST_WEBGL_FALLBACK").is_some_and(|value| value == "1")
    }
    #[cfg(not(all(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    )))]
    {
        device.limits().max_storage_buffers_per_shader_stage == 0
    }
}

/// One production frame, backed by either the window or its hidden capture target.
pub struct GpuFrame {
    pub texture: wgpu::Texture,
    surface: Option<wgpu::SurfaceTexture>,
    web_present: Option<Arc<web_present::WebPresent>>,
}

impl GpuFrame {
    fn from_surface(surface: wgpu::SurfaceTexture) -> Self {
        Self {
            texture: surface.texture.clone(),
            surface: Some(surface),
            web_present: None,
        }
    }

    /// Hand the acquired surface texture to the queue. wgpu 30 moved
    /// presentation off `SurfaceTexture`, so the caller passes its queue.
    pub fn present(self, queue: &wgpu::Queue) {
        if let Some(surface) = self.surface {
            if let Some(presenter) = self.web_present {
                presenter.present(&surface);
            }
            queue.present(surface);
        }
    }
}

/// A second window's swapchain sharing this context's device and pipelines.
/// It backs the startup recovery dialog, the one modal window drawn outside
/// the game's main window.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub struct ModalSurface {
    surface: WindowSurface,
    config: wgpu::SurfaceConfiguration,
    /// The winit window backing the swapchain, kept so a lost surface can be
    /// rebuilt with `Instance::create_surface`.
    window: Arc<Window>,
}

/// Derived render target for an explicitly hidden diagnostic window.
struct CaptureTarget {
    texture: wgpu::Texture,
}

impl CaptureTarget {
    fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> Self {
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("Hidden Capture Frame"),
                size: wgpu::Extent3d {
                    width: config.width,
                    height: config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if cfg!(target_os = "horizon") {
                    config.format.add_srgb_suffix()
                } else {
                    config.format
                },
                // Frames are read back and copied like a window frame's; an
                // OpenGL surface's own usage is a render target only.
                usage: config.usage | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &config.view_formats,
            }),
        }
    }

    fn resize(&mut self, device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) {
        *self = Self::new(device, config);
    }

    fn frame(&self) -> GpuFrame {
        GpuFrame {
            texture: self.texture.clone(),
            surface: None,
            web_present: None,
        }
    }
}

/// Borrowed, serialization-ready identity of the adapter selected for this GPU
/// context. This is observation only: it mirrors the immutable `AdapterInfo`
/// captured during adapter selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuAdapterObservation<'a> {
    pub name: &'a str,
    pub vendor: u32,
    pub device: u32,
    pub device_type: wgpu::DeviceType,
    pub driver: &'a str,
    pub driver_info: &'a str,
    pub backend: wgpu::Backend,
}

impl<'a> From<&'a wgpu::AdapterInfo> for GpuAdapterObservation<'a> {
    fn from(info: &'a wgpu::AdapterInfo) -> Self {
        Self {
            name: info.name.as_str(),
            vendor: info.vendor,
            device: info.device,
            device_type: info.device_type,
            driver: info.driver.as_str(),
            driver_info: info.driver_info.as_str(),
            backend: info.backend,
        }
    }
}

/// Holds all wgpu state needed for rendering.
///
/// Created once during app initialization when the window becomes available.
/// Other render modules borrow its device and queue ([`Self::device`],
/// [`Self::queue`]); the surface changes only through its operations
/// ([`Self::resize`], [`Self::set_vsync`]).
pub struct GpuContext {
    /// The thread frames reach the driver on. First, so it finishes the frame
    /// on its way and ends before the surface and device below drop.
    handoff: super::frame_handoff::FrameHandoff,
    /// The GPU surface we render to (tied to the window).
    // Loading progress shares the GPU context with asset uploads. Only this
    // owner locks the surface, briefly, to acquire or replace a lost swapchain.
    // Android suspension drops it while retaining the device and game resources.
    surface: Mutex<Option<WindowSurface>>,
    instance: wgpu::Instance,
    /// The window a swapchain is made from; `None` for an offscreen context.
    window: Option<Arc<Window>>,
    /// The logical GPU device — used to create buffers, textures, pipelines.
    ///
    /// Kept in an `Arc` so the device's own error handler can hold a `Weak`
    /// back to it instead of a strong `wgpu::Device` clone, which would form a
    /// reference cycle inside wgpu-core and keep the device alive after
    /// `GpuContext` is dropped.
    device: Arc<wgpu::Device>,
    /// The selected adapter, kept so a second window (the startup recovery
    /// dialog) can configure a swapchain on the same device.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    adapter: wgpu::Adapter,
    /// The command queue — used to submit render commands to the GPU.
    queue: super::frame_handoff::HandoffQueue,
    /// Current surface configuration (format, size, present mode).
    config: wgpu::SurfaceConfiguration,
    /// The texture format the surface uses (needed when creating pipelines).
    surface_format: wgpu::TextureFormat,
    /// Exact identity returned by the adapter that backs this context.
    adapter_info: wgpu::AdapterInfo,
    capture_target: Option<CaptureTarget>,
    /// Frames drawn while the window is minimised or hidden (a dashboard
    /// streaming a spectator), so its picture keeps coming. Created on first
    /// use and sized with the window.
    #[cfg(feature = "telemetry-dashboard")]
    offscreen_frame: Mutex<Option<CaptureTarget>>,
    /// The GPU time of each frame, while the Performance Stats panel shows.
    timer: super::gpu_timer::GpuTimer,
    /// VERA's whole-viewport colour-vision filter. Every present path shares
    /// it, including the synchronous loading repaints outside the frame loop.
    color_vision: super::color_vision::ColorVisionFilter,
    /// Where frames are composed when the surface can only be drawn to: the
    /// browser canvas and the OpenGL compatibility mode. `None` elsewhere.
    web_present: Option<Arc<web_present::WebPresent>>,
    /// Vulkan pipeline cache on Horizon so NVK reuses compiled Tegra shader
    /// binaries across launches instead of recompiling all pipelines on CPU.
    #[cfg(target_os = "horizon")]
    pipeline_cache: Option<wgpu::PipelineCache>,
}

/// The context of every [`GpuContext::new`] failure: this computer has no
/// graphics adapter, driver or surface the renderer can use. Startup tells the
/// player about the graphics driver when it finds this in an error.
#[derive(Debug)]
pub struct GraphicsUnavailable;

impl std::fmt::Display for GraphicsUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No usable graphics adapter or driver")
    }
}

impl GpuContext {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub async fn new_browser(window: Arc<Window>, display: OwnedDisplayHandle) -> Result<Self> {
        // The browser picks its one API itself; there is no start record to name the adapter in.
        Self::new_async(window, display, false, wgpu::Backends::empty(), |_| {}).await
    }

    /// Initialize wgpu with the given window.
    ///
    /// This blocks on async wgpu calls using [`block_on`]. Safe to call from
    /// winit's sync ApplicationHandler::resumed().
    /// `hidden_capture` is the startup owner's deliberate capture choice, not
    /// the current visibility/occlusion of a player's ordinary window.
    pub fn new(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hidden_capture: bool,
        backends: wgpu::Backends,
        on_adapter: impl FnOnce(&wgpu::AdapterInfo),
    ) -> Result<Self> {
        block_on(Self::new_async(
            window,
            display,
            hidden_capture,
            backends,
            on_adapter,
        ))
        .context(GraphicsUnavailable)
    }

    /// Initialize wgpu for a hidden run with no window.
    ///
    /// Frames render into a texture of this size and are read back, never
    /// presented: the Android map-picture helper runs in a service with no
    /// activity. `CaptureTarget` already provides that texture for a hidden
    /// capture window; here it is the only frame source.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn new_offscreen(size: (u32, u32), backends: wgpu::Backends) -> Result<Self> {
        block_on(Self::new_offscreen_async(size, backends)).context(GraphicsUnavailable)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    async fn new_offscreen_async(size: (u32, u32), backends: wgpu::Backends) -> Result<Self> {
        let (width, height) = (size.0.max(1), size.1.max(1));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: instance_flags(),
            backend_options: env_backend_options(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .context("No suitable GPU adapter found — is a GPU available?")?;
        let adapter_info = adapter.get_info();
        log::info!(
            "Using GPU adapter (offscreen): {} ({:?}, driver {} {})",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.driver,
            adapter_info.driver_info
        );
        crate::util::crash::set_gpu_info(
            &adapter_info.name,
            &format!("{:?}", adapter_info.backend),
            &adapter_info.driver,
            &adapter_info.driver_info,
        );
        let texture_dim = requested_texture_dim(
            adapter_info.backend,
            adapter_info.device_type,
            adapter.limits().max_texture_dimension_2d,
        );
        // OpenGL gets the WebGL2 fallback's device, as a windowed start does.
        let gl_fallback = adapter_info.backend == wgpu::Backend::Gl;
        let (device, queue) = request_device(&adapter, texture_dim, gl_fallback).await?;
        let device = Arc::new(device);
        watch_device_loss(&device);
        // RGBA renders on every backend; the readback hands it over as BGRA
        // (`PendingTextureReadback`).
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        let capture_target = CaptureTarget::new(&device, &config);
        let handoff = super::frame_handoff::FrameHandoff::new();
        let queue = super::frame_handoff::HandoffQueue::new(queue, handoff.waiter());
        Ok(Self {
            handoff,
            surface: Mutex::new(None),
            instance,
            window: None,
            device,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            adapter,
            queue,
            config,
            surface_format: format,
            adapter_info,
            capture_target: Some(capture_target),
            #[cfg(feature = "telemetry-dashboard")]
            offscreen_frame: Mutex::new(None),
            timer: super::gpu_timer::GpuTimer::default(),
            color_vision: super::color_vision::ColorVisionFilter::new(),
            web_present: None,
            #[cfg(target_os = "horizon")]
            pipeline_cache: None,
        })
    }

    /// Async initialization — called by new() via block_on(). `backends` is
    /// what this start asks wgpu for, and `on_adapter` hears which adapter
    /// was chosen before the driver is asked for a device, the call a driver
    /// can hang in (`persistence::startup_backend::starting`).
    async fn new_async(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hidden_capture: bool,
        backends: wgpu::Backends,
        on_adapter: impl FnOnce(&wgpu::AdapterInfo),
    ) -> Result<Self> {
        // The instance over the APIs this start asks for, the surface it
        // draws to and the adapter that can; `choose_adapter` says how the
        // APIs and DirectX 12's shader compilers are chosen.
        let phase_timer = crate::util::time::Instant::now();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let ChosenAdapter {
            instance,
            surface,
            adapter,
            backend_options: chosen_backend_options,
            fxc_after_dxc,
        } = choose_adapter(&window, display, backends).await?;
        // Browsers without a usable WebGPU adapter fall back to WebGL2. A
        // surface-less probe with the adapter options used below decides
        // first: a canvas given a WebGPU context can no longer create WebGL2.
        // wgpu's own probe (util::is_browser_webgpu_supported) asks with
        // default options, which can succeed where this request fails.
        // The browser's APIs are its own.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = backends;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let instance: wgpu::Instance = {
            let probe = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::BROWSER_WEBGPU,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let webgpu = probe
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    // wgpu 30 can round reported limits into WebGPU buckets;
                    // off keeps the probe asking for exact limits as in 29.x.
                    apply_limit_buckets: false,
                })
                .await
                .is_ok();
            if !webgpu {
                log::warn!("WebGPU adapter unavailable; using the WebGL2 fallback");
            }
            wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: if webgpu {
                    wgpu::Backends::BROWSER_WEBGPU
                } else {
                    wgpu::Backends::GL
                },
                flags: instance_flags(),
                ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display))
            })
        };

        // The surface is what we draw pixels to, and the adapter (physical
        // device) one that can render to it.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let surface: wgpu::Surface<'static> = instance
            .create_surface(window.clone())
            .context("Failed to create wgpu surface from window")?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let adapter: wgpu::Adapter = instance
            .request_adapter(&adapter_options(&surface))
            .await
            .context("No suitable GPU adapter found — is a GPU available?")?;

        log::info!(
            "GPU startup phase: adapter selected at {:?}",
            phase_timer.elapsed()
        );
        let adapter_info = adapter.get_info();
        log::info!(
            "Using GPU adapter: {} ({:?}, driver {} {})",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.driver,
            adapter_info.driver_info
        );
        crate::util::crash::set_gpu_info(
            &adapter_info.name,
            &format!("{:?}", adapter_info.backend),
            &adapter_info.driver,
            &adapter_info.driver_info,
        );
        // wgpu compiles DirectX 12 shaders with Microsoft's DXC when
        // dxcompiler.dll sits beside the game, where the Windows installer puts
        // it (`.github/release/windows/fetch-dxc.ps1`), and otherwise with
        // Windows' 2015 FXC (`Dx12Compiler::Auto`), which `choose_adapter`
        // also falls back to for a card DXC hides; a player's log says which.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if adapter_info.backend == wgpu::Backend::Dx12 {
            log::info!(
                "DirectX 12 shaders compile with {}",
                dx12_compiler_log_label(
                    fxc_after_dxc,
                    &chosen_backend_options.dx12.shader_compiler,
                    dxc_beside_game(),
                ),
            );
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if cfg!(target_os = "windows")
            && adapter_info.backend == wgpu::Backend::Vulkan
            && chosen_backend_options.vulkan.swapchain_kind != wgpu::VulkanSwapchainKind::Native
        {
            log::info!(
                "Requested Vulkan swapchain kind: {:?} (WGPU_VULKAN_SWAPCHAIN_KIND); wgpu-hal falls back to Native if DXGI/D3D12 interop is unavailable",
                chosen_backend_options.vulkan.swapchain_kind,
            );
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            *DEVICE_IDENTITY
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(DeviceIdentity {
                backend: adapter_info.backend,
                vendor: adapter_info.vendor,
                device: adapter_info.device,
                name: adapter_info.name.clone(),
                device_type: adapter_info.device_type,
                driver: adapter_info.driver.clone(),
                driver_info: adapter_info.driver_info.clone(),
            });
        }
        on_adapter(&adapter_info);

        // Atlas sizing is bounded by whatever limits we *request*, not by the hardware.
        let adapter_limits = adapter.limits();
        let texture_dim = requested_texture_dim(
            adapter_info.backend,
            adapter_info.device_type,
            adapter_limits.max_texture_dimension_2d,
        );
        log::info!(
            "GPU limits: max_texture_dimension_2d={} (requesting {texture_dim}{})",
            adapter_limits.max_texture_dimension_2d,
            if texture_dim
                < adapter_limits
                    .max_texture_dimension_2d
                    .min(MAX_USEFUL_TEXTURE_DIM)
            {
                ", the shared-memory graphics cap"
            } else {
                ""
            },
        );

        // OpenGL runs the WebGL2 fallback renderers: the browser's WebGL2
        // context, and on the desktop the compatibility mode `choose_adapter`
        // falls back to (`gl_compatibility`).
        let gl_fallback = adapter_info.backend == wgpu::Backend::Gl;
        let (device, queue) = request_device(&adapter, texture_dim, gl_fallback).await?;
        log::info!(
            "GPU startup phase: device ready at {:?}",
            phase_timer.elapsed()
        );
        // A device whose shader compiler refuses storage arrays, which only
        // the native renderers read, is asked for again as OpenGL's is, and
        // the fallback draws on it. Only the device kept is watched: what the
        // dropped one did must not mark the game's device lost.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let refusal = if gl_fallback {
            None
        } else {
            storage_array_refusal(&device).await
        };
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (device, queue, fallback) = match refusal {
            Some(error) => {
                log::warn!(
                    "{}'s shader compiler refused storage arrays; drawing without storage \
                     buffers or compute, as in OpenGL compatibility mode: {error}",
                    adapter_info.name
                );
                drop((device, queue));
                let (device, queue) = request_device(&adapter, texture_dim, true).await?;
                (device, queue, true)
            }
            None => (device, queue, gl_fallback),
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let fallback = gl_fallback;
        let device = Arc::new(device);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        log::info!(
            "GPU startup phase: storage probe done at {:?}",
            phase_timer.elapsed()
        );
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        watch_device_loss(&device);
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        crate::render::graphics_loss::watch(&device);

        // Pick the best texture format for the surface.
        // This is usually Bgra8UnormSrgb on Windows, Bgra8Unorm on some other platforms.
        let surface_caps: wgpu::SurfaceCapabilities = surface.get_capabilities(&adapter);
        let (surface_format, needs_srgb_frame) =
            window_format(&surface_caps.formats, cfg!(target_os = "horizon"))?;
        // On a linear-only Horizon window every pass needs the same sRGB
        // frame, including zoom and overlays that create their own views.
        // The existing presenter copies the encoded bytes to the window.
        // The browser canvas and an OpenGL surface are drawn to only
        // (`web_present`); frames are composed in a texture of their own.
        // Metal's window frames can be copied, so a Metal device asked for as
        // OpenGL's still draws into them.
        let present_offscreen = cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) || gl_fallback
            || needs_srgb_frame;
        let required_surface_usages = if present_offscreen {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
        };
        if !surface_caps.usages.contains(required_surface_usages) {
            bail!(
                "exact stock-shell presentation requires surface usages \
                 {required_surface_usages:?}, adapter exposes {:?}",
                surface_caps.usages
            );
        }
        let downlevel = adapter.get_downlevel_capabilities();
        // The WebGL2 fallback replaces the requirements below with
        // render-target equivalents; see `webgl_fallback`.
        let webgl = fallback;
        if !webgl && !downlevel.flags.contains(wgpu::DownlevelFlags::VIEW_FORMATS) {
            bail!(
                "exact stock-shell presentation requires compatible sRGB/unorm \
                 texture views, adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }
        // The packed sprite resolve reads its compute results through a
        // writable storage binding (terrain_packed.rs). Reject an insufficient
        // downlevel adapter here rather than panicking later during bind group
        // layout validation.
        if !webgl
            && !downlevel
                .flags
                .contains(wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE)
        {
            bail!(
                "native sprite drawing requires fragment-writable storage, \
                 adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }
        // The packed sprite stencil and its destination snapshot share a pass
        // with per-attachment write masks (terrain_packed.rs).
        if !webgl
            && !downlevel
                .flags
                .contains(wgpu::DownlevelFlags::INDEPENDENT_BLEND)
        {
            bail!(
                "native sprite drawing requires per-attachment write masks, \
                 adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }
        // Desktop OpenGL has no reinterpreting views, so `web_present` can
        // only copy the sRGB frame to an sRGB window surface.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if gl_fallback && !surface_format.has_srgb_suffix() {
            bail!(
                "OpenGL presentation requires an sRGB window surface, adapter offers {:?}",
                surface_caps.formats
            );
        }

        // Configure the surface with our chosen format and the window's current size.
        let window_size: winit::dpi::PhysicalSize<u32> = window.inner_size();
        let (present_mode, desired_maximum_frame_latency) = present_settings(true);
        let config: wgpu::SurfaceConfiguration = wgpu::SurfaceConfiguration {
            usage: required_surface_usages,
            format: surface_format,
            width: window_size.width.max(1), // wgpu panics on 0-sized surfaces
            height: window_size.height.max(1),
            // `App::sync_present_mode` applies the Options page's VSync box
            // once the profile is loaded.
            present_mode,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency,
            // wgpu 30 selects an HDR colour space per surface format; Auto keeps
            // the pre-30 sRGB behaviour for every desktop and WebGL2 backend.
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        log::info!(
            "Configuring the surface: {}x{} {:?}, {:?}",
            config.width,
            config.height,
            config.format,
            config.present_mode
        );
        let mut surface = WindowSurface::Ready(surface);
        surface.reconfigure(|s| configure_surface(s, &device, &config));
        if matches!(surface, WindowSurface::Ready(_)) {
            log::info!(
                "GPU startup phase: surface configured at {:?}",
                phase_timer.elapsed()
            );
        }
        let web_present = present_offscreen
            .then(|| Arc::new(web_present::WebPresent::new(&device, &queue, &config)));
        let surface_format = if present_offscreen {
            surface_format.add_srgb_suffix()
        } else {
            surface_format
        };
        // wgpu-hal 31.0.1 Metal acquire_texture returns SurfaceError::Occluded
        // once a macOS NSWindow has been visible and loses
        // NSWindowOcclusionStateVisible. Render deliberately hidden captures
        // offscreen with the same format/usages; the normal render, loading,
        // readback and capture-driver paths remain shared. Ordinary occluded
        // windows retain swapchain skip/recovery.
        // https://docs.rs/wgpu-hal/31.0.1/src/wgpu_hal/metal/surface.rs.html#369-395
        let capture_target = hidden_capture.then(|| CaptureTarget::new(&device, &config));
        // The timer builds a compute pipeline, and an old driver's shader
        // compiler can fail on one: an Intel Iris Pro's Metal compiler did
        // on wgpu's indirect-call check ([`instance_flags`]). wgpu reports
        // that as an internal error, which would end the game; it goes untimed.
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let timer = super::gpu_timer::GpuTimer::new(&device, &queue);
        let (validation, internal) = (validation.pop(), internal.pop());
        let timer = match validation.await.or(internal.await) {
            None => timer,
            Some(error) => {
                log::warn!("GPU timer unavailable, frames go untimed: {error}");
                super::gpu_timer::GpuTimer::default()
            }
        };

        log::info!(
            "GPU initialized: {}x{}, format={:?}",
            config.width,
            config.height,
            surface_format
        );

        let handoff = super::frame_handoff::FrameHandoff::new();
        let queue = super::frame_handoff::HandoffQueue::new(queue, handoff.waiter());
        Ok(Self {
            handoff,
            surface: Mutex::new(Some(surface)),
            instance,
            window: Some(window),
            device,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            adapter,
            queue,
            config,
            surface_format,
            adapter_info,
            capture_target,
            #[cfg(feature = "telemetry-dashboard")]
            offscreen_frame: Mutex::new(None),
            timer,
            color_vision: super::color_vision::ColorVisionFilter::new(),
            web_present,
            #[cfg(target_os = "horizon")]
            pipeline_cache: None,
        })
    }

    /// Optional Vulkan pipeline cache for accelerating shader pipeline creation.
    pub fn pipeline_cache(&self) -> Option<&wgpu::PipelineCache> {
        #[cfg(target_os = "horizon")]
        {
            self.pipeline_cache.as_ref()
        }
        #[cfg(not(target_os = "horizon"))]
        {
            None
        }
    }

    /// Driver- and hardware-keyed filename suffix for persisting the Vulkan
    /// pipeline cache on Horizon.
    #[cfg(target_os = "horizon")]
    pub fn pipeline_cache_key(&self) -> Option<String> {
        wgpu::util::pipeline_cache_key(&self.adapter_info)
    }

    /// Initialize the Horizon Vulkan pipeline cache from optional persisted
    /// bytes. Invalid or driver-mismatched data safely falls back to an empty
    /// cache (`fallback: true`).
    #[cfg(target_os = "horizon")]
    pub fn init_pipeline_cache(&mut self, initial_data: Option<&[u8]>) {
        if !self.device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            log::info!("Horizon Vulkan pipeline cache feature unavailable on this device");
            return;
        }
        // SAFETY: `fallback: true` allows wgpu/Vulkan to discard stale or
        // mismatched cache payloads safely instead of failing device creation.
        let cache = unsafe {
            self.device
                .create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("Horizon NVK Pipeline Cache"),
                    data: initial_data,
                    fallback: true,
                })
        };
        match initial_data {
            Some(bytes) => {
                log::info!(
                    "Loaded Horizon Vulkan pipeline cache ({} bytes seed)",
                    bytes.len()
                );
            }
            None => {
                log::info!("Created empty Horizon Vulkan pipeline cache");
            }
        }
        self.pipeline_cache = Some(cache);
    }

    /// Retrieve the serialized Vulkan pipeline cache bytes for persistence.
    #[cfg(target_os = "horizon")]
    pub fn pipeline_cache_data(&self) -> Option<Vec<u8>> {
        self.pipeline_cache.as_ref().and_then(|cache| cache.get_data())
    }

    /// The logical GPU device, which buffers, textures and pipelines are
    /// made on.
    pub fn device(&self) -> &wgpu::Device {
        self.device.as_ref()
    }

    /// The command queue. Each use waits for the frame on its way to the
    /// driver (`frame_handoff::HandoffQueue`).
    pub fn queue(&self) -> &super::frame_handoff::HandoffQueue {
        &self.queue
    }

    /// The surface's configuration: its size, format and present mode.
    pub fn config(&self) -> &wgpu::SurfaceConfiguration {
        &self.config
    }

    /// The texture format the surface uses, which pipelines that draw to it
    /// are made for.
    pub fn surface_format(&self) -> wgpu::TextureFormat {
        self.surface_format
    }

    /// The GPU time of each frame, while the Performance Stats panel shows.
    pub fn timer(&self) -> &super::gpu_timer::GpuTimer {
        &self.timer
    }

    /// Publish this frame's colour-vision correction; `None` means `Off`.
    /// The frame loop calls this once per frame, so the synchronous loading
    /// repaints (which present outside the frame loop) use the same value.
    pub fn set_color_vision_matrix(&self, matrix: Option<super::color_vision::Mat3>) {
        self.color_vision.set_matrix(matrix);
    }

    /// Apply the published correction as the last draw before `present`.
    pub fn encode_color_vision(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        self.color_vision
            .encode(&self.device, &self.queue, encoder, target);
    }

    /// Create a swapchain for a second window (the startup recovery dialog)
    /// that draws through this context's device and surface format. Returns
    /// `None` when this context cannot present a second window directly
    /// (capture, browser offscreen presenter, or a surface format the pipeline
    /// does not target); the caller then keeps the in-window status card.
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub fn create_modal_surface(
        &self,
        window: Arc<Window>,
        width: u32,
        height: u32,
        color_vision: bool,
    ) -> Result<Option<ModalSurface>> {
        if self.capture_target.is_some() || self.web_present.is_some() {
            return Ok(None);
        }
        let surface = self
            .instance
            .create_surface(window.clone())
            .context("create startup dialog surface")?;
        let caps = surface.get_capabilities(&self.adapter);
        // The colour correction pass takes a copy of the finished dialog.
        // Keep render-only surfaces usable when the filter is off.
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if color_vision {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        if caps.formats.is_empty()
            || !caps.formats.contains(&self.surface_format)
            || !caps.usages.contains(usage)
        {
            return Ok(None);
        }
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            let Some(&mode) = caps.alpha_modes.first() else {
                return Ok(None);
            };
            mode
        };
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            let Some(&mode) = caps.present_modes.first() else {
                return Ok(None);
            };
            mode
        };
        let config = wgpu::SurfaceConfiguration {
            usage,
            format: self.surface_format,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            alpha_mode,
            view_formats: Vec::new(),
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        configure_surface(&surface, &self.device, &config)?;
        Ok(Some(ModalSurface {
            surface: WindowSurface::Ready(surface),
            config,
            window,
        }))
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub fn resize_modal_surface(&self, modal: &mut ModalSurface, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.handoff.waiter().wait();
        modal.config.width = width;
        modal.config.height = height;
        modal
            .surface
            .reconfigure(|s| configure_surface(s, &self.device, &modal.config));
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub fn acquire_modal_frame(&self, modal: &mut ModalSurface) -> Result<Option<GpuFrame>> {
        let _acquire = crate::util::observability::enter_acquire();
        self.handoff.waiter().wait();
        let frame = modal.surface.acquire(
            || {
                let surface = self
                    .instance
                    .create_surface(modal.window.clone())
                    .context("recreate startup dialog surface")?;
                let caps = surface.get_capabilities(&self.adapter);
                if !caps.formats.contains(&modal.config.format)
                    || !caps.usages.contains(modal.config.usage)
                    || !caps.alpha_modes.contains(&modal.config.alpha_mode)
                    || !caps.present_modes.contains(&modal.config.present_mode)
                {
                    bail!("recreated startup dialog surface does not support its configuration");
                }
                Ok(surface)
            },
            |s| configure_surface(s, &self.device, &modal.config),
            wgpu::Surface::get_current_texture,
        )?;
        // The dialog can fall back to the main window immediately.
        if matches!(modal.surface, WindowSurface::RetryAt(_)) {
            bail!("startup dialog surface unavailable");
        }
        Ok(frame.map(GpuFrame::from_surface))
    }

    /// Finish and submit `encoder`, then present `frame`, on the hand-off
    /// thread (`frame_handoff`). Bounded submissions the frame already made
    /// stay ahead of this one, as they went through the queue on this thread.
    pub fn hand_off_frame(
        &self,
        encoder: wgpu::CommandEncoder,
        frame: GpuFrame,
    ) -> super::frame_handoff::FrameSubmission {
        let queue = (*self.queue).clone();
        let index = Arc::new(std::sync::OnceLock::new());
        let submitted = Arc::clone(&index);
        self.handoff.send(move || {
            crate::util::observability::handoff_stage(
                crate::util::observability::HandoffStage::Submit,
            );
            let _ = submitted.set(queue.submit(std::iter::once(encoder.finish())));
            crate::util::observability::handoff_stage(
                crate::util::observability::HandoffStage::Present,
            );
            frame.present(&queue);
        });
        super::frame_handoff::FrameSubmission::new(index, self.handoff.waiter())
    }

    /// The time this thread spent blocked on a frame on its way to the driver
    /// since the last call.
    pub fn take_handoff_wait(&self) -> crate::util::time::Duration {
        self.handoff.waiter().take_waited()
    }

    /// Return a borrowed capture-only view of the selected adapter identity.
    pub fn capture_adapter_observation(&self) -> GpuAdapterObservation<'_> {
        GpuAdapterObservation::from(&self.adapter_info)
    }

    /// The adapter's name when it is the system's software renderer, which
    /// draws with the processor: Windows' Microsoft Basic Render Driver or
    /// Mesa's llvmpipe. wgpu keeps it as the last choice when no graphics card
    /// and driver qualify (`request_adapter` sorts `DeviceType::Cpu` last
    /// instead of leaving it out); Metal never offers one.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn software_renderer(&self) -> Option<&str> {
        (self.adapter_info.device_type == wgpu::DeviceType::Cpu)
            .then_some(self.adapter_info.name.as_str())
    }

    /// The graphics API the device draws through.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn graphics_api(&self) -> wgpu::Backend {
        self.adapter_info.backend
    }

    /// What the driver said once it has lost the graphics device: it crashed,
    /// Windows reset it after it stopped responding (TDR), or the card ran out
    /// of memory. Nothing reaches the screen after that, while the game would
    /// run on behind a black window. `None` while the device works.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn device_lost(&self) -> Option<&str> {
        lost_device()
    }

    /// The window the canvas belongs to, for the device that replaces a
    /// lost WebGL context (`App::recover_graphics`).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn window(&self) -> Arc<Window> {
        self.window
            .clone()
            .expect("a browser context draws on its canvas's window")
    }

    /// What happened once the browser has lost the canvas's WebGL context
    /// (`web::graphics_loss`); `None` while it works.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn device_lost(&self) -> Option<&str> {
        crate::render::graphics_loss::lost()
    }

    /// Whether this device draws from the system's memory
    /// ([`shared_memory_graphics`]).
    pub fn shared_memory_graphics(&self) -> bool {
        shared_memory_graphics(self.adapter_info.backend, self.adapter_info.device_type)
    }

    /// Why DirectX 12 lost the device, in the driver's own terms: a GPU that
    /// stopped responding (Windows ends that after two seconds), a reset, a
    /// driver internal error or a rejected call. wgpu reports every one as
    /// "Device is lost", so the reason comes from `GetDeviceRemovedReason` on
    /// the raw device, which DirectX defines for exactly this state. `None` on
    /// other APIs and platforms.
    #[cfg(windows)]
    pub fn device_removed_reason(&self) -> Option<String> {
        use windows::Win32::Graphics::Dxgi;
        if self.adapter_info.backend != wgpu::Backend::Dx12 {
            return None;
        }
        // SAFETY: the hal device is only read, through a method DirectX 12
        // defines for a lost device, and the guard is dropped before the
        // device could be.
        let hal = unsafe { self.device.as_hal::<wgpu::hal::api::Dx12>() }?;
        // SAFETY: as above: a read of the live hal device.
        let result = unsafe { hal.raw_device().GetDeviceRemovedReason() };
        let error = match result {
            Ok(()) => return Some("DirectX reports no removal".to_owned()),
            Err(error) => error,
        };
        let code = error.code();
        let meaning = if code == Dxgi::DXGI_ERROR_DEVICE_HUNG {
            "DXGI_ERROR_DEVICE_HUNG: the GPU stopped responding to its commands, which Windows ends after two seconds"
        } else if code == Dxgi::DXGI_ERROR_DEVICE_RESET {
            "DXGI_ERROR_DEVICE_RESET: the driver reset the GPU"
        } else if code == Dxgi::DXGI_ERROR_DEVICE_REMOVED {
            "DXGI_ERROR_DEVICE_REMOVED: the adapter was removed or its driver updated"
        } else if code == Dxgi::DXGI_ERROR_DRIVER_INTERNAL_ERROR {
            "DXGI_ERROR_DRIVER_INTERNAL_ERROR: the driver failed inside itself"
        } else if code == Dxgi::DXGI_ERROR_INVALID_CALL {
            "DXGI_ERROR_INVALID_CALL: the driver was given a call it rejects"
        } else {
            "an unlisted reason"
        };
        Some(format!("DirectX removal reason {code}: {meaning}"))
    }

    #[cfg(not(windows))]
    pub fn device_removed_reason(&self) -> Option<String> {
        None
    }

    /// Whether the window currently owns a render surface.
    #[cfg(target_os = "android")]
    pub fn has_surface(&self) -> bool {
        self.surface
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Release Android's native surface before the suspended callback returns.
    /// Device resources survive; no acquisition can recreate the surface until
    /// the next resumed callback explicitly restores it.
    /// https://docs.rs/winit/0.30.13/winit/application/trait.ApplicationHandler.html#method.suspended
    #[cfg(target_os = "android")]
    pub fn suspend_surface(&mut self) {
        self.handoff.waiter().wait();
        drop(
            self.surface
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }

    /// Rebuild the swapchain against the window's current native surface.
    ///
    /// Android destroys the activity's surface when the screen turns off or the
    /// app goes to the background, and winit's `Window` reports the replacement
    /// native handle once it is resumed. A wgpu surface keeps the handle it was
    /// created with, so it can never present again — reconfiguring it is not
    /// enough, it has to be replaced.
    /// Retain the configured dimensions here: the app's existing resize owner
    /// updates the depth and offscreen targets together with the surface.
    #[cfg(target_os = "android")]
    pub fn restore_surface(&mut self) -> anyhow::Result<()> {
        self.handoff.waiter().wait();
        let slot = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            return Ok(());
        }
        let window = self
            .window
            .as_ref()
            .context("this context has no window to restore a surface from")?;
        let surface = self
            .instance
            .create_surface(window.clone())
            .context("recreate the wgpu surface after a resume")?;
        let mut surface = WindowSurface::Ready(surface);
        surface.reconfigure(|s| configure_surface(s, &self.device, &self.config));
        if matches!(surface, WindowSurface::Ready(_)) {
            log::info!(
                "Surface restored at {}x{}",
                self.config.width,
                self.config.height
            );
        }
        *slot = Some(surface);
        Ok(())
    }

    /// Handle window resize — reconfigure the surface with new dimensions.
    ///
    /// Called from ApplicationHandler::window_event when WindowEvent::Resized fires.
    /// Ignores zero-sized dimensions (happens during window minimize on some platforms).
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return; // Minimized window — skip reconfigure
        }
        // Configuring a surface needs its last frame presented.
        self.handoff.waiter().wait();
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
        {
            surface.reconfigure(|s| configure_surface(s, &self.device, &self.config));
        }
        if let Some(target) = &mut self.capture_target {
            target.resize(&self.device, &self.config);
        }
        // The offscreen target a hidden window draws into follows the window.
        #[cfg(feature = "telemetry-dashboard")]
        if let Some(target) = self
            .offscreen_frame
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            target.resize(&self.device, &self.config);
        }
        if self.web_present.is_some() {
            self.web_present = Some(Arc::new(web_present::WebPresent::new(
                &self.device,
                &self.queue,
                &self.config,
            )));
        }
        log::debug!("Surface resized to {}x{}", width, height);
    }

    /// Present in step with the display (`Fifo`), or as soon as a frame is
    /// drawn: `AutoNoVsync` takes `Immediate`, else `Mailbox`, else `Fifo`, so
    /// a surface without the first two keeps syncing. The Options page's
    /// VSync box (`[VERA] VSync=`).
    /// https://docs.rs/wgpu/31.0.1/wgpu/enum.PresentMode.html
    pub fn set_vsync(&mut self, vsync: bool) {
        let (mode, latency) = present_settings(vsync);
        if self.config.present_mode == mode && self.config.desired_maximum_frame_latency == latency
        {
            return;
        }
        // Configuring a surface needs its last frame presented.
        self.handoff.waiter().wait();
        self.config.present_mode = mode;
        self.config.desired_maximum_frame_latency = latency;
        if let Some(surface) = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
        {
            surface.reconfigure(|s| configure_surface(s, &self.device, &self.config));
        }
        log::info!("Surface present mode: {mode:?}");
    }

    /// Take the window's next frame to draw into, or `None` when there is none
    /// this time and the next redraw should try again.
    ///
    /// A stale or suboptimal swapchain is reconfigured once and asked again;
    /// a lost surface is recreated first, as wgpu requires. Timeout and
    /// occlusion skip this redraw. If the driver rejects configuration, a
    /// later redraw creates a fresh surface before acquiring another frame.
    /// https://docs.rs/wgpu/31.0.1/wgpu/enum.CurrentSurfaceTexture.html
    pub fn acquire_frame(&self) -> Result<Option<GpuFrame>> {
        let _acquire = crate::util::observability::enter_acquire();
        // Rebuilding a window cannot repair a lost device. Leave that to
        // the application's device-loss handler.
        if self.device_lost().is_some() {
            return Ok(None);
        }
        // A surface gives out one frame at a time, and drawing keeps plain
        // queue clones that do not wait for themselves (`HandoffQueue`).
        self.handoff.waiter().wait();
        let mut surface = self.surface.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(target) = &self.capture_target {
            return Ok(Some(target.frame()));
        }
        let Some(surface) = surface.as_mut() else {
            return Ok(None);
        };
        // A minimised window has no surface to acquire, but the whole-map
        // viewer reads its picture from the frame this pass draws. Draw it
        // offscreen so a hidden match keeps streaming to the dashboard.
        #[cfg(feature = "telemetry-dashboard")]
        if self.window.as_ref().is_some_and(|window| {
            window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(true)
        }) {
            let mut slot = self
                .offscreen_frame
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let target = slot.get_or_insert_with(|| CaptureTarget::new(&self.device, &self.config));
            return Ok(Some(target.frame()));
        }
        surface
            .acquire(
                || {
                    let window = self
                        .window
                        .as_ref()
                        .context("no window to recreate a surface from")?;
                    self.instance
                        .create_surface(window.clone())
                        .context("recreate lost wgpu surface")
                },
                |s| {
                    log::info!(
                        "Recovering window surface at {}x{}",
                        self.config.width,
                        self.config.height
                    );
                    configure_surface(s, &self.device, &self.config)
                },
                wgpu::Surface::get_current_texture,
            )
            .map(|frame| {
                frame.map(|surface| {
                    let frame = GpuFrame::from_surface(surface);
                    match &self.web_present {
                        Some(present) => GpuFrame {
                            texture: present.texture.clone(),
                            web_present: Some(Arc::clone(present)),
                            ..frame
                        },
                        None => frame,
                    }
                })
            })
    }

    /// Create a depth texture matching the current surface dimensions.
    ///
    /// Must be recreated whenever the window is resized (surface dimensions change).
    /// Uses Depth32Float format matching the batch pipeline's depth_stencil state.
    pub fn create_depth_texture(&self) -> wgpu::TextureView {
        self.create_depth_texture_of((self.config.width, self.config.height))
    }

    /// A depth texture of `size`, for a frame that draws at a resolution other
    /// than the window's (the telemetry spectator's whole-map picture).
    pub fn create_depth_texture_of(&self, size: (u32, u32)) -> wgpu::TextureView {
        let texture: wgpu::Texture = self.device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Depth Texture"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        texture.create_view(&Default::default())
    }
}

/// What the driver said when it lost the process's graphics device
/// (`watch_device_loss`), for [`GpuContext::device_lost`] and for the panic
/// hook: a panic after the loss (wgpu's own, on the first buffer it maps on
/// the dead device, or any renderer's) is the loss's consequence, and the
/// player is told about the driver, not about an internal error
/// (`app::system_dialog::report_panic`). The game has one device; a second
/// context would share this.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
static LOST_DEVICE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The process's graphics device: the API and adapter it runs on, for the
/// start record (`persistence::startup_backend`) when the device is lost
/// before startup finishes, which the panic hook reports too.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Clone)]
pub struct DeviceIdentity {
    pub backend: wgpu::Backend,
    /// PCI vendor and device ids, the same on every API.
    pub vendor: u32,
    pub device: u32,
    pub name: String,
    pub device_type: wgpu::DeviceType,
    pub driver: String,
    pub driver_info: String,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl DeviceIdentity {
    /// The adapter info this identity was recorded from, reconstructed for
    /// the GPU memory report without keeping a second global copy.
    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        let mut info = wgpu::AdapterInfo::new(self.device_type, self.backend);
        info.name = self.name.clone();
        info.vendor = self.vendor;
        info.device = self.device;
        info.driver = self.driver.clone();
        info.driver_info = self.driver_info.clone();
        info
    }
}

/// The last adapter chosen wins: a start whose first API could not start goes
/// on with another (`persistence::startup_backend::after_failure`), and the
/// record must hear of the API the game runs on, not the one it gave up.
/// Process-wide, behind a lock, because the panic hook reads it from
/// whichever thread panicked (`persistence::startup_backend::record_loss`).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
static DEVICE_IDENTITY: Mutex<Option<DeviceIdentity>> = Mutex::new(None);

/// The device the game runs on, once `GpuContext::new` chose it.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn device_identity() -> Option<DeviceIdentity> {
    DEVICE_IDENTITY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Whether the chosen adapter draws from shared system memory.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn device_shared_memory() -> bool {
    DEVICE_IDENTITY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|identity| shared_memory_graphics(identity.backend, identity.device_type))
}

/// The driver's message once the graphics device is lost; `None` while it
/// works. See [`GpuContext::device_lost`].
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn lost_device() -> Option<&'static str> {
    LOST_DEVICE.get().map(String::as_str)
}

/// Watch `device` for its loss. wgpu reports a loss once, on whichever thread
/// met the driver's error (this one, the frame hand-off thread or a loading
/// thread); its message is kept for [`GpuContext::device_lost`] and logged.
/// Every resource is invalid after a loss, so the work recorded until the
/// frame loop sees it fails validation: those errors are logged, not fatal.
/// Before a loss an error still ends the game, as wgpu's default handler
/// (`default_error_handler`) does.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn watch_device_loss(device: &Arc<wgpu::Device>) {
    device.set_device_lost_callback(move |reason, message| {
        // Mark the loss before logging or starting any background work, so
        // validation errors raised on other threads during the loss are never
        // mistaken for pre-loss fatal errors.
        let _ = LOST_DEVICE.set(message);
        log::error!(
            "Graphics device lost ({reason:?}): {}",
            LOST_DEVICE.get().map_or("", String::as_str)
        );
        vera20k_util::util::diagnostics::request_system_events_for_current_run("GPU device lost");
    });
    let logged = std::sync::atomic::AtomicBool::new(false);
    // `wgpu-core` stores this handler inside the device's error sink. A strong
    // `wgpu::Device` clone here would keep the device alive through its own
    // handler and leak it after `GpuContext` drops; the handler only borrows
    // the device while `GpuContext` still owns it.
    let error_device = Arc::downgrade(device);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        if lost_device().is_none() {
            let device = error_device.upgrade();
            fatal_gpu_error(error, device.as_deref());
        }
        if !logged.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!("Ignoring wgpu errors on the lost device, the first: {error}");
        }
    }));
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn fatal_gpu_error(error: wgpu::Error, device: Option<&wgpu::Device>) -> ! {
    let (crumb, detail) = match &error {
        wgpu::Error::OutOfMemory { .. } => ("gpu/oom", 1),
        wgpu::Error::Validation { .. } => ("gpu/error", 2),
        wgpu::Error::Internal { .. } => ("gpu/error", 3),
    };
    crate::util::crash::breadcrumb(crumb, detail);
    if matches!(&error, wgpu::Error::OutOfMemory { .. }) {
        vera20k_util::util::diagnostics::request_system_events_for_current_run(
            "wgpu out of memory",
        );
    }
    let report = super::gpu_memory::fatal_report(device, &error);
    log::error!("Handling wgpu errors as fatal by default");
    log::error!("{report}");
    panic!("wgpu error: {error}\n{report}\n");
}

/// The device and queue `adapter` gives the renderers: the native ones', or
/// with `fallback` the WebGL2 fallback's, which they detect through
/// [`webgl_fallback`].
///
/// `Limits::default()` caps 2D textures at 8192, a portability baseline
/// rather than a hardware one: desktop GPUs commonly do 16384, and the unit
/// atlas is sized against what is requested here. `texture_dim` is what the
/// adapter offers, bounded by what the atlases can use.
///
/// WebGL2 has no storage buffers or compute, so the WebGPU baseline is
/// unattainable there; the fallback asks for what the adapter offers, without
/// storage or compute. Desktop OpenGL and Metal may offer both, but asking for
/// none gives the fallback the device it was written for. The GPU timer marks
/// with a compute pass that writes a storage buffer, so the fallback goes
/// untimed.
async fn request_device(
    adapter: &wgpu::Adapter,
    texture_dim: u32,
    fallback: bool,
) -> Result<(wgpu::Device, wgpu::Queue)> {
    let required_limits = if fallback {
        let webgl2 = wgpu::Limits::downlevel_webgl2_defaults();
        wgpu::Limits {
            max_texture_dimension_2d: texture_dim,
            max_storage_buffers_per_shader_stage: webgl2.max_storage_buffers_per_shader_stage,
            // wgpu 31 normalizes the aggregate to the largest per-stage limit.
            // Inheriting any of these from the adapter would restore storage
            // support and make webgl_fallback select the native renderers.
            max_storage_buffers_in_vertex_stage: webgl2.max_storage_buffers_in_vertex_stage,
            max_storage_buffers_in_fragment_stage: webgl2.max_storage_buffers_in_fragment_stage,
            max_storage_textures_per_shader_stage: webgl2.max_storage_textures_per_shader_stage,
            max_storage_textures_in_vertex_stage: webgl2.max_storage_textures_in_vertex_stage,
            max_storage_textures_in_fragment_stage: webgl2.max_storage_textures_in_fragment_stage,
            max_dynamic_storage_buffers_per_pipeline_layout: webgl2
                .max_dynamic_storage_buffers_per_pipeline_layout,
            max_storage_buffer_binding_size: webgl2.max_storage_buffer_binding_size,
            max_compute_workgroup_storage_size: webgl2.max_compute_workgroup_storage_size,
            max_compute_invocations_per_workgroup: webgl2.max_compute_invocations_per_workgroup,
            max_compute_workgroup_size_x: webgl2.max_compute_workgroup_size_x,
            max_compute_workgroup_size_y: webgl2.max_compute_workgroup_size_y,
            max_compute_workgroup_size_z: webgl2.max_compute_workgroup_size_z,
            max_compute_workgroups_per_dimension: webgl2.max_compute_workgroups_per_dimension,
            ..adapter.limits()
        }
    } else {
        wgpu::Limits {
            max_texture_dimension_2d: texture_dim,
            ..wgpu::Limits::default()
        }
    };
    let required_features = if fallback {
        wgpu::Features::empty()
    } else {
        #[allow(unused_mut)]
        let mut features = super::gpu_timer::GpuTimer::features(adapter);
        #[cfg(target_os = "horizon")]
        if adapter.features().contains(wgpu::Features::PIPELINE_CACHE) {
            features |= wgpu::Features::PIPELINE_CACHE;
        }
        features
    };
    // This call and the surface's configuration are the driver's, and an old
    // one can hang in either: an Intel HD 620's 2017 Vulkan driver never
    // returned from them, and its log ended at the limits line. Each is
    // named, so a log that stops here says which.
    log::info!("Requesting the graphics device");
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("RA2 Device"),
            required_features,
            required_limits,
            ..Default::default()
        })
        .await
        .context("Failed to create wgpu device")
}

/// What the shader compiler said, if it refused a pipeline that reads
/// storage arrays, as only the native renderers do: the surface lines'
/// operations, the shell presentation's codebook and the chrono screen's trig
/// table. An Intel Iris Pro's Metal compiler built every other pipeline the
/// game reached, yet refused each that read one ("Compiler encountered an
/// internal error"): wgpu's indirect-call check (`instance_flags`), then the
/// surface lines, and the game could not start. Error scopes hold the
/// refusal, which `watch_device_loss` would make fatal.
///
/// In wgpu 31 `create_shader_module` validation errors no longer embed WGSL
/// compiler diagnostics, so `ShaderModule::get_compilation_info` is appended
/// when present.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn storage_array_refusal(device: &wgpu::Device) -> Option<String> {
    // A word array and a record array, as the codebook and the operations
    // are, each read in the fragment stage.
    const PROBE: &str = "
struct Record { word: u32, signed: i32 }
@group(0) @binding(0) var<storage, read> words: array<u32>;
@group(0) @binding(1) var<storage, read> records: array<Record>;
@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(f32(index & 1u), f32(index >> 1u), 0.0, 1.0);
}
@fragment fn fs(@builtin(position) position: vec4f) -> @location(0) u32 {
    let record = records[u32(position.y)];
    return words[u32(position.x)] + record.word + bitcast<u32>(record.signed);
}";
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Storage array probe"),
        source: wgpu::ShaderSource::Wgsl(PROBE.into()),
    });
    let _ = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Storage array probe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::TextureFormat::R32Uint.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let (validation, internal) = (validation.pop(), internal.pop());
    let error = validation.await.or(internal.await)?;
    let info = module.get_compilation_info().await;
    Some(format_shader_refusal(&error.to_string(), &info.messages))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn format_shader_refusal(error: &str, messages: &[wgpu::CompilationMessage]) -> String {
    if messages.is_empty() {
        return error.to_owned();
    }
    let details: Vec<String> = messages
        .iter()
        .map(|message| {
            let kind = match message.message_type {
                wgpu::CompilationMessageType::Error => "error",
                wgpu::CompilationMessageType::Warning => "warning",
                wgpu::CompilationMessageType::Info => "info",
            };
            let text = message.message.trim();
            match message.location {
                Some(loc) => format!(
                    "{kind} at {}:{}: {text}",
                    loc.line_number, loc.line_position
                ),
                None => format!("{kind}: {text}"),
            }
        })
        .collect();
    format!("{error}; shader compilation info: {}", details.join(" | "))
}

/// Run `future` to completion on the calling thread.
///
/// Wakes are recorded in a flag behind a condvar rather than the thread's park
/// token, which code inside `poll` could consume.
pub fn block_on<F: Future>(future: F) -> F::Output {
    struct Signal {
        woken: Mutex<bool>,
        condvar: Condvar,
    }

    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.condvar.notify_one();
        }
    }

    let signal = Arc::new(Signal {
        woken: Mutex::new(false),
        condvar: Condvar::new(),
    });
    let waker = Waker::from(Arc::clone(&signal));
    let mut context = TaskContext::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        let mut woken = signal.woken.lock().unwrap_or_else(PoisonError::into_inner);
        while !*woken {
            woken = signal
                .condvar
                .wait(woken)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *woken = false;
    }
}

/// The present mode and queued pictures for the VSync box: `Fifo` in step
/// with the display, else `AutoNoVsync` (`Immediate`, else `Mailbox`, else
/// `Fifo`).
///
/// VSync keeps wgpu's default two pictures queued, as every build before the
/// box did. With one, the CPU and GPU no longer overlap: a picture whose work
/// takes longer than one refresh waits for the next, and since a lent tick
/// starts once per picture, the game itself slows to half speed. Without VSync
/// a present never waits for the screen, so one queued picture only cuts the
/// input delay.
/// https://docs.rs/wgpu/31.0.1/wgpu/struct.SurfaceConfiguration.html#structfield.desired_maximum_frame_latency
fn present_settings(vsync: bool) -> (wgpu::PresentMode, u32) {
    if vsync {
        (wgpu::PresentMode::Fifo, 2)
    } else {
        (wgpu::PresentMode::AutoNoVsync, 1)
    }
}

/// The adapter request every start makes: one that can draw to `surface`,
/// the discrete card where a machine has two.
fn adapter_options<'a, 'b>(surface: &'a wgpu::Surface<'b>) -> wgpu::RequestAdapterOptions<'a, 'b> {
    wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: Some(surface),
        force_fallback_adapter: false,
        // wgpu 30 can round the adapter's reported limits down to the
        // WebGPU bucket it belongs to; off keeps the exact 29.x limits.
        apply_limit_buckets: false,
    }
}

/// Sanitize `options` for the wgpu features compiled into this binary.
/// `wgpu` is built without `static-dxc`, so `Dx12Compiler::StaticDxc` would
/// panic inside `Instance::new` on Windows; downgrade it to `Auto`.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn sanitize_backend_options(mut options: wgpu::BackendOptions) -> (wgpu::BackendOptions, bool) {
    let downgraded_static_dxc =
        matches!(options.dx12.shader_compiler, wgpu::Dx12Compiler::StaticDxc);
    if downgraded_static_dxc {
        options.dx12.shader_compiler = wgpu::Dx12Compiler::Auto;
    }
    (options, downgraded_static_dxc)
}

/// Backend options from wgpu's environment variables (such as
/// `WGPU_VULKAN_SWAPCHAIN_KIND` and `WGPU_DX12_COMPILER`), sanitized for this
/// build's enabled features.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn env_backend_options() -> wgpu::BackendOptions {
    let (options, downgraded) =
        sanitize_backend_options(wgpu::BackendOptions::from_env_or_default());
    if downgraded {
        log::warn!(
            "WGPU_DX12_COMPILER=staticdxc is unavailable (static-dxc feature not enabled); using automatic DX12 compiler selection"
        );
    }
    options
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn apply_dx12_compiler_override(
    mut options: wgpu::BackendOptions,
    compiler_override: Option<wgpu::Dx12Compiler>,
) -> wgpu::BackendOptions {
    if let Some(compiler) = compiler_override {
        options.dx12.shader_compiler = compiler;
    }
    options
}

/// Human-readable description of the active DirectX 12 shader compiler for
/// startup logs.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn dx12_compiler_log_label(
    fxc_after_dxc: bool,
    compiler: &wgpu::Dx12Compiler,
    dxc_beside: bool,
) -> std::borrow::Cow<'static, str> {
    if fxc_after_dxc {
        return std::borrow::Cow::Borrowed("FXC: the driver has no Shader Model 6 for DXC");
    }
    match compiler {
        wgpu::Dx12Compiler::Fxc => std::borrow::Cow::Borrowed("FXC (WGPU_DX12_COMPILER)"),
        wgpu::Dx12Compiler::DynamicDxc { dxc_path } => {
            std::borrow::Cow::Owned(format!("DXC ({dxc_path}, WGPU_DX12_COMPILER)"))
        }
        wgpu::Dx12Compiler::StaticDxc | wgpu::Dx12Compiler::Auto => {
            if dxc_beside {
                std::borrow::Cow::Borrowed("DXC (dxcompiler.dll beside the game)")
            } else {
                std::borrow::Cow::Borrowed("FXC: no dxcompiler.dll beside the game")
            }
        }
    }
}

/// A wgpu instance over `backends` with `backend_options`. wgpu requires the
/// display at instance creation for Wayland EGL:
/// https://docs.rs/wgpu-types/31.0.1/wgpu_types/struct.InstanceDescriptor.html
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn instance_with(
    backends: wgpu::Backends,
    display: &OwnedDisplayHandle,
    backend_options: wgpu::BackendOptions,
) -> wgpu::Instance {
    let mut descriptor =
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
    descriptor.backends = backends;
    descriptor.flags = instance_flags();
    descriptor.backend_options = backend_options;
    wgpu::Instance::new(descriptor)
}

/// wgpu's flags for the build without its indirect-call check. That check
/// guards `draw_indirect` and `dispatch_workgroups_indirect`, which VERA never
/// calls, yet wgpu builds its compute pipeline with every device, and a
/// device whose pipeline fails is refused: an Intel Iris Pro's Metal compiler
/// failed on it ("Compiler encountered an internal error"), and the game
/// could not start. `WGPU_VALIDATION_INDIRECT_CALL=1` turns it back on.
fn instance_flags() -> wgpu::InstanceFlags {
    wgpu::InstanceFlags::from_build_config()
        .difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL)
        .with_env()
}

/// Whether `dxcompiler.dll` sits beside the game, where wgpu's
/// `Dx12Compiler::Auto` loads it from. Only a DirectX 12 start asks.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn dxc_beside_game() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("dxcompiler.dll")))
        .is_some_and(|dll| dll.is_file())
}

/// The instance, surface and adapter a start draws through, and whether the
/// adapter came through FXC after DXC had hidden it.
///
/// Where a driver offers Vulkan and DirectX 12, wgpu takes Vulkan, the first
/// API it lists. An Intel card is the exception: its Vulkan driver has hung
/// in the device request, old and current, so the start asks DirectX 12 for
/// the card it found through Vulkan (`prefer_dx12_for`), with DXC and then
/// with FXC, and keeps Vulkan only when DirectX 12 offers no card. A start
/// record asks for one API alone (`persistence::startup_backend`). wgpu's
/// own override (`WGPU_BACKEND`) wins over either, for reproducible shroud
/// GPU comparisons.
///
/// wgpu's DirectX 12 backend compiles shaders with Microsoft's DXC where
/// `dxcompiler.dll` sits beside the game, and then lists no card whose driver
/// stops at Shader Model 5.1, since DXC's output needs 6.0 (wgpu-hal
/// `dx12/adapter.rs`: "don't expose this adapter if it doesn't support
/// DXIL"). Intel's drivers before 15.60 and NVIDIA's before 387.92, both of
/// late 2017, are such: an HD 620 on 21.20.16.4574 drew a match through
/// DirectX 12 before the DLL shipped and found only Windows' software
/// renderer, which draws with the processor, after. So a start that finds no
/// card, or only the processor, asks DirectX 12 again with FXC, Windows' own
/// compiler, which every such driver serves, and keeps the card that answers.
/// The second instance costs milliseconds, on a start that was headed for
/// the processor anyway.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
struct ChosenAdapter {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    backend_options: wgpu::BackendOptions,
    fxc_after_dxc: bool,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn choose_adapter(
    window: &Arc<Window>,
    display: OwnedDisplayHandle,
    backends: wgpu::Backends,
) -> Result<ChosenAdapter> {
    let phase_timer = crate::util::time::Instant::now();
    let backends = backends.with_env();
    let base_options = env_backend_options();
    let (surface_backends, (instance, surface)) = startup_surface(
        backends,
        cfg!(target_os = "windows"),
        wgpu::Backends::from_env().is_some(),
        |apis| {
            let instance = instance_with(apis, &display, base_options.clone());
            let surface = instance
                .create_surface(window.clone())
                .context("Failed to create wgpu surface from window")?;
            Ok((instance, surface))
        },
    )?;
    let split_vulkan_probe =
        surface_backends == wgpu::Backends::VULKAN && surface_backends != backends;
    log::info!(
        "GPU startup phase: instance and surface at {:?}",
        phase_timer.elapsed()
    );
    let first = instance.request_adapter(&adapter_options(&surface)).await;
    log::info!(
        "GPU startup phase: adapter requested at {:?}",
        phase_timer.elapsed()
    );
    // Preserve a usable software adapter while looking for hardware via
    // FXC or OpenGL below. The old combined request kept one as a last resort.
    let (instance, surface, first) =
        if split_vulkan_probe && !first.as_ref().is_ok_and(graphics_card) {
            log::info!("Vulkan found no graphics card, trying DirectX 12");
            let dx12 = dx12_adapter(window, &display, base_options.clone()).await;
            select_fallback_adapter((instance, surface, first), dx12, graphics_card)
        } else {
            (instance, surface, first)
        };
    let found = first.as_ref().ok().map(wgpu::Adapter::get_info);
    if cfg!(target_os = "windows")
        && let Some(info) = &found
        && prefer_dx12_for(info.backend, info.vendor, backends)
    {
        let attempts: &[Option<wgpu::Dx12Compiler>] =
            if matches!(base_options.dx12.shader_compiler, wgpu::Dx12Compiler::Auto) {
                &[None, Some(wgpu::Dx12Compiler::Fxc)]
            } else {
                &[None]
            };
        for compiler_override in attempts {
            let fxc = matches!(compiler_override, Some(wgpu::Dx12Compiler::Fxc));
            let options =
                apply_dx12_compiler_override(base_options.clone(), compiler_override.clone());
            if let Some((dx12, dx12_surface, card)) =
                dx12_adapter(window, &display, options.clone()).await
                && graphics_card(&card)
            {
                let card_info = card.get_info();
                log::warn!(
                    "Vulkan offered {} (driver {} {}), an Intel driver that has hung in the device request; DirectX 12 offers the card as {} (driver {} {}), so the game draws through DirectX 12{}",
                    info.name,
                    info.driver,
                    info.driver_info,
                    card_info.name,
                    card_info.driver,
                    card_info.driver_info,
                    if fxc {
                        " with FXC: its driver has no Shader Model 6 for DXC"
                    } else {
                        ""
                    }
                );
                log_adapters(&instance, backends).await;
                return Ok(ChosenAdapter {
                    instance: dx12,
                    surface: dx12_surface,
                    adapter: card,
                    backend_options: options,
                    fxc_after_dxc: fxc,
                });
            }
        }
    }
    if cfg!(target_os = "windows")
        && retry_dx12_with_fxc(
            found.as_ref().map(|info| info.device_type),
            backends,
            &base_options.dx12.shader_compiler,
        )
    {
        let fxc_options =
            apply_dx12_compiler_override(base_options.clone(), Some(wgpu::Dx12Compiler::Fxc));
        if let Some((fxc, fxc_surface, adapter)) =
            dx12_adapter(window, &display, fxc_options.clone()).await
            && graphics_card(&adapter)
        {
            let info = adapter.get_info();
            log::warn!(
                "DirectX 12 with DXC offered {}; {} (driver {} {}) answers with FXC, so its driver has no Shader Model 6 and the game draws through it with FXC. A graphics driver from late 2017 or newer would allow DXC",
                match found {
                    Some(_) => "only the software renderer",
                    None => "no adapter",
                },
                info.name,
                info.driver,
                info.driver_info
            );
            log_adapters(&fxc, wgpu::Backends::DX12).await;
            return Ok(ChosenAdapter {
                instance: fxc,
                surface: fxc_surface,
                adapter,
                backend_options: fxc_options,
                fxc_after_dxc: true,
            });
        }
    }
    if !first.as_ref().is_ok_and(graphics_card)
        && let Some((gl, gl_surface, adapter)) =
            gl_compatibility(window, &display, backends, &base_options).await
    {
        log_adapters(&instance, backends).await;
        return Ok(ChosenAdapter {
            instance: gl,
            surface: gl_surface,
            adapter,
            backend_options: base_options,
            fxc_after_dxc: false,
        });
    }
    let adapter = match first {
        Ok(adapter) => adapter,
        Err(error) => {
            log_adapters(&instance, backends).await;
            return Err(error).context("No suitable GPU adapter found — is a GPU available?");
        }
    };
    // The chosen adapter is logged by the caller. Offering the complete list
    // costs an extra adapter enumeration on every start, so it is kept for a
    // software fallback or a failed request, where knowing what else the
    // machine offered is what the log is for.
    if !graphics_card(&adapter) {
        log_adapters(&instance, backends).await;
    }
    Ok(ChosenAdapter {
        instance,
        surface,
        adapter,
        backend_options: base_options,
        fxc_after_dxc: false,
    })
}

/// On an automatic Windows start, defer DirectX 12 until Vulkan needs
/// a fallback. A missing Vulkan driver can fail surface creation before
/// adapter selection even runs. Keep the instance and surface together
/// and report which backends actually produced them.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn startup_surface<T>(
    backends: wgpu::Backends,
    windows: bool,
    env_override: bool,
    mut create: impl FnMut(wgpu::Backends) -> Result<T>,
) -> Result<(wgpu::Backends, T)> {
    if !windows || env_override || backends != wgpu::Backends::PRIMARY {
        return Ok((backends, create(backends)?));
    }
    match create(wgpu::Backends::VULKAN) {
        Ok(pair) => Ok((wgpu::Backends::VULKAN, pair)),
        Err(error) => {
            log::warn!("Vulkan surface unavailable ({error:#}), trying DirectX 12");
            let pair = create(wgpu::Backends::DX12)
                .with_context(|| format!("DirectX 12 surface failed after Vulkan ({error:#})"))?;
            Ok((wgpu::Backends::DX12, pair))
        }
    }
}

/// Whether `adapter` is a graphics card rather than the processor's software
/// renderer (`GpuContext::software_renderer`).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn graphics_card(adapter: &wgpu::Adapter) -> bool {
    adapter.get_info().device_type != wgpu::DeviceType::Cpu
}

/// Keep the adapter together with the instance and surface it can draw to.
/// Called when Vulkan has no hardware. A DirectX software adapter is useful
/// only if Vulkan has no adapter at all.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn select_fallback_adapter<I, S, A, E>(
    vulkan: (I, S, Result<A, E>),
    dx12: Option<(I, S, A)>,
    hardware: impl FnOnce(&A) -> bool,
) -> (I, S, Result<A, E>) {
    match dx12 {
        Some((instance, surface, adapter)) if vulkan.2.is_err() || hardware(&adapter) => {
            (instance, surface, Ok(adapter))
        }
        _ => vulkan,
    }
}

/// Request DirectX 12 alone, including its software renderer.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn dx12_adapter(
    window: &Arc<Window>,
    display: &OwnedDisplayHandle,
    backend_options: wgpu::BackendOptions,
) -> Option<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    let instance = instance_with(wgpu::Backends::DX12, display, backend_options);
    let surface = instance.create_surface(window.clone()).ok()?;
    let adapter = instance
        .request_adapter(&adapter_options(&surface))
        .await
        .ok()?;
    Some((instance, surface, adapter))
}

/// The PCI vendor of Intel's graphics.
const INTEL_VENDOR: u32 = 0x8086;

/// Whether a start whose first adapter is an Intel card through Vulkan asks
/// DirectX 12 for the same card instead (`choose_adapter`). Intel's Vulkan
/// driver has hung in the device request on an HD 620, on its 2017 package
/// (21.20.16.4574) and on its 2023 one (31.0.101.2145), where DirectX 12 on
/// the same card starts; other vendors keep wgpu's preference, Vulkan. A
/// start that asks for Vulkan alone (`[VERA] GraphicsAPI=`, `WGPU_BACKEND`)
/// keeps it.
fn prefer_dx12_for(backend: wgpu::Backend, vendor: u32, backends: wgpu::Backends) -> bool {
    backend == wgpu::Backend::Vulkan
        && vendor == INTEL_VENDOR
        && backends.contains(wgpu::Backends::DX12)
}

/// OpenGL in compatibility mode, for a start whose APIs (`choose_adapter`)
/// found no graphics card: wgpu leaves only the software renderer then,
/// which draws nothing playable. Older integrated graphics end up there:
/// Intel's 4th generation has DirectX 12 resource binding tier 1, which
/// wgpu-hal 31 `dx12/adapter.rs` refuses ("We require Tier 2"), and no
/// Vulkan driver. Its OpenGL driver is the card's, and the renderers' WebGL2
/// fallback draws through it (`webgl_fallback`).
///
/// `None`, keeping the start's own adapter, where the start asked for OpenGL
/// itself (`WGPU_BACKEND=gl`), where it asked for one API and the others
/// have a card (the record or the player chose that API), and where OpenGL
/// too offers only a software renderer or no sRGB window surface, which the
/// compatibility presentation needs (`web_present`).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn gl_compatibility(
    window: &Arc<Window>,
    display: &OwnedDisplayHandle,
    backends: wgpu::Backends,
    base_options: &wgpu::BackendOptions,
) -> Option<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    if backends.contains(wgpu::Backends::GL) {
        return None;
    }
    if backends != wgpu::Backends::PRIMARY
        && instance_with(wgpu::Backends::PRIMARY, display, base_options.clone())
            .enumerate_adapters(wgpu::Backends::PRIMARY)
            .await
            .iter()
            .any(graphics_card)
    {
        return None;
    }
    let gl = instance_with(wgpu::Backends::GL, display, base_options.clone());
    let surface = match gl.create_surface(window.clone()) {
        Ok(surface) => surface,
        Err(error) => {
            log::info!("OpenGL compatibility mode unavailable: {error}");
            return None;
        }
    };
    let adapter = match gl.request_adapter(&adapter_options(&surface)).await {
        Ok(adapter) => adapter,
        Err(error) => {
            log::info!("OpenGL compatibility mode unavailable: {error}");
            return None;
        }
    };
    let srgb = surface
        .get_capabilities(&adapter)
        .formats
        .iter()
        .any(|format| format.has_srgb_suffix());
    let name = adapter.get_info().name;
    if !graphics_card(&adapter) || !srgb {
        log::info!(
            "OpenGL compatibility mode unavailable: {name} is a software renderer or offers no sRGB window surface"
        );
        return None;
    }
    log::warn!(
        "No graphics card qualified for Vulkan, DirectX 12 or Metal; using {name} through OpenGL in compatibility mode"
    );
    Some((gl, surface, adapter))
}

/// Whether a start that found no graphics card through its first instance
/// asks DirectX 12 again with FXC (`choose_adapter`): it asked for DirectX
/// 12 with automatic compiler selection and found no adapter, or only the
/// processor's software renderer, which wgpu sorts last (`request_adapter`),
/// so a card on any API would have won. An explicit `WGPU_DX12_COMPILER`
/// override (`Fxc` or `DynamicDxc`) is honored without retrying.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn retry_dx12_with_fxc(
    found: Option<wgpu::DeviceType>,
    backends: wgpu::Backends,
    compiler: &wgpu::Dx12Compiler,
) -> bool {
    backends.contains(wgpu::Backends::DX12)
        && matches!(compiler, wgpu::Dx12Compiler::Auto)
        && found.is_none_or(|kind| kind == wgpu::DeviceType::Cpu)
}

/// One line naming every adapter `instance` offers through `backends`, so a
/// player's log says what their machine had besides the one chosen.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn log_adapters(instance: &wgpu::Instance, backends: wgpu::Backends) {
    let offered: Vec<String> = instance
        .enumerate_adapters(backends)
        .await
        .iter()
        .map(|adapter| {
            let info = adapter.get_info();
            format!(
                "{} ({:?}, {:?}, driver {} {})",
                info.name, info.backend, info.device_type, info.driver, info.driver_info
            )
        })
        .collect();
    log::info!("Graphics adapters offered: {}", offered.join("; "));
}

/// The second result requests an sRGB composition texture when Horizon
/// exposes only a linear swapchain. Other targets keep their own fallback.
fn window_format(
    formats: &[wgpu::TextureFormat],
    horizon: bool,
) -> Result<(wgpu::TextureFormat, bool)> {
    if let Some(&format) = formats.iter().find(|format| format.has_srgb_suffix()) {
        return Ok((format, false));
    }
    if horizon {
        use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm};
        let &format = formats
            .iter()
            .find(|&&f| matches!(f, Bgra8Unorm | Rgba8Unorm))
            .context("Horizon needs an 8-bit RGBA or BGRA window surface")?;
        return Ok((format, true));
    }
    Ok((*formats.first().context("No window surface format")?, false))
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Poll;

    use super::{CaptureTarget, block_on, present_settings, requested_texture_dim};

    #[test]
    fn horizon_composes_in_srgb_only_when_the_window_needs_it() {
        use wgpu::TextureFormat::*;
        for linear in [Rgba8Unorm, Bgra8Unorm] {
            let native = linear.add_srgb_suffix();
            assert_eq!(
                super::window_format(&[linear, native], true).unwrap(),
                (native, false)
            );
            assert_eq!(
                super::window_format(&[Rgba16Float, linear], true).unwrap(),
                (linear, true)
            );
            assert_eq!(
                super::window_format(&[linear], false).unwrap(),
                (linear, false)
            );
        }
        assert!(super::window_format(&[Rgba16Float], true).is_err());
        assert!(super::window_format(&[], true).is_err());
    }

    /// With VSync a picture over one refresh must not wait a whole refresh
    /// more: two pictures stay queued. Without it, one keeps input delay low.
    #[test]
    fn vsync_keeps_two_pictures_queued() {
        assert_eq!(present_settings(true), (wgpu::PresentMode::Fifo, 2));
        assert_eq!(present_settings(false), (wgpu::PresentMode::AutoNoVsync, 1));
    }

    /// A start that DirectX 12 with DXC left on the processor, or with no
    /// adapter at all, asks again with FXC; one that found a card, or never
    /// asked for DirectX 12, does not.
    #[test]
    fn only_a_start_without_a_card_asks_directx_12_again_with_fxc() {
        use super::retry_dx12_with_fxc;
        use wgpu::DeviceType::{Cpu, IntegratedGpu};
        let auto = wgpu::Dx12Compiler::Auto;
        assert!(retry_dx12_with_fxc(Some(Cpu), wgpu::Backends::DX12, &auto));
        assert!(retry_dx12_with_fxc(None, wgpu::Backends::PRIMARY, &auto));
        assert!(!retry_dx12_with_fxc(
            Some(IntegratedGpu),
            wgpu::Backends::DX12,
            &auto,
        ));
        assert!(!retry_dx12_with_fxc(
            Some(Cpu),
            wgpu::Backends::VULKAN,
            &auto,
        ));
        // Explicit WGPU_DX12_COMPILER overrides skip automatic FXC retries.
        assert!(!retry_dx12_with_fxc(
            Some(Cpu),
            wgpu::Backends::DX12,
            &wgpu::Dx12Compiler::Fxc,
        ));
        assert!(!retry_dx12_with_fxc(
            None,
            wgpu::Backends::PRIMARY,
            &wgpu::Dx12Compiler::DynamicDxc {
                dxc_path: "custom/dxcompiler.dll".to_owned(),
            },
        ));
    }

    /// A start keeps the native renderers where the storage array probe
    /// builds, and asks for the fallback's device where it is refused. A
    /// working device builds it; the fallback's device, without storage
    /// buffers, refuses it, and its error scopes hold the refusal: wgpu's own
    /// handler would panic, as the game's ends it (`watch_device_loss`).
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn the_storage_array_probe_is_refused_only_without_storage_arrays() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("this test requires a wgpu adapter");
        let info = adapter.get_info();
        let dim = requested_texture_dim(
            info.backend,
            info.device_type,
            adapter.limits().max_texture_dimension_2d,
        );
        let (native, _queue) = block_on(super::request_device(&adapter, dim, false)).unwrap();
        assert!(native.limits().max_storage_buffers_per_shader_stage > 0);
        assert!(block_on(super::storage_array_refusal(&native)).is_none());
        let (fallback, _queue) = block_on(super::request_device(&adapter, dim, true)).unwrap();
        let limits = fallback.limits();
        // Check the production fallback discriminator, not webgl_fallback's
        // test-only environment override, and all inputs to normalization.
        assert_eq!(limits.max_storage_buffers_per_shader_stage, 0);
        assert_eq!(limits.max_storage_buffers_in_vertex_stage, 0);
        assert_eq!(limits.max_storage_buffers_in_fragment_stage, 0);
        assert_eq!(limits.max_storage_textures_per_shader_stage, 0);
        assert_eq!(limits.max_storage_textures_in_vertex_stage, 0);
        assert_eq!(limits.max_storage_textures_in_fragment_stage, 0);
        assert_eq!(limits.max_compute_invocations_per_workgroup, 0);
        let reason = block_on(super::storage_array_refusal(&fallback))
            .expect("fallback device without storage buffers must refuse storage array probe");
        assert!(!reason.is_empty());
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn invalid_shader_module_exposes_compilation_info_messages() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("this test requires a wgpu adapter");
        let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request device for shader compilation info test");
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Invalid WGSL probe"),
            source: wgpu::ShaderSource::Wgsl("@vertex fn bad() -> u32 { return 1.0; }".into()),
        });
        let error = block_on(scope.pop()).expect("invalid WGSL must raise a validation error");
        let info = block_on(module.get_compilation_info());
        assert!(
            !info.messages.is_empty(),
            "wgpu 31 must report WGSL diagnostics via get_compilation_info"
        );
        let formatted = super::format_shader_refusal(&error.to_string(), &info.messages);
        assert!(
            formatted.contains("shader compilation info:"),
            "{formatted}"
        );
    }

    #[test]
    fn sanitize_backend_options_downgrades_unavailable_static_dxc() {
        let mut options = wgpu::BackendOptions::default();
        options.vulkan.swapchain_kind = wgpu::VulkanSwapchainKind::DxgiFromHwnd;
        options.dx12.shader_compiler = wgpu::Dx12Compiler::StaticDxc;

        let (sanitized, downgraded) = super::sanitize_backend_options(options);
        assert!(downgraded);
        assert!(matches!(
            sanitized.dx12.shader_compiler,
            wgpu::Dx12Compiler::Auto
        ));
        assert_eq!(
            sanitized.vulkan.swapchain_kind,
            wgpu::VulkanSwapchainKind::DxgiFromHwnd
        );

        let (kept, downgraded) = super::sanitize_backend_options(sanitized);
        assert!(!downgraded);
        assert!(matches!(
            kept.dx12.shader_compiler,
            wgpu::Dx12Compiler::Auto
        ));
    }

    #[test]
    fn dx12_compiler_override_preserves_other_backend_options() {
        let mut base = wgpu::BackendOptions::default();
        base.vulkan.swapchain_kind = wgpu::VulkanSwapchainKind::DxgiFromHwnd;
        base.dx12.shader_compiler = wgpu::Dx12Compiler::DynamicDxc {
            dxc_path: "custom/dxcompiler.dll".to_owned(),
        };

        let kept = super::apply_dx12_compiler_override(base.clone(), None);
        assert_eq!(
            kept.vulkan.swapchain_kind,
            wgpu::VulkanSwapchainKind::DxgiFromHwnd
        );
        assert!(matches!(
            kept.dx12.shader_compiler,
            wgpu::Dx12Compiler::DynamicDxc { .. }
        ));

        let overridden = super::apply_dx12_compiler_override(base, Some(wgpu::Dx12Compiler::Fxc));
        assert_eq!(
            overridden.vulkan.swapchain_kind,
            wgpu::VulkanSwapchainKind::DxgiFromHwnd
        );
        assert!(matches!(
            overridden.dx12.shader_compiler,
            wgpu::Dx12Compiler::Fxc
        ));
    }

    #[test]
    fn dx12_compiler_log_label_reflects_fallback_and_env_override() {
        use super::dx12_compiler_log_label;
        assert_eq!(
            dx12_compiler_log_label(true, &wgpu::Dx12Compiler::Fxc, true),
            "FXC: the driver has no Shader Model 6 for DXC"
        );
        assert_eq!(
            dx12_compiler_log_label(false, &wgpu::Dx12Compiler::Fxc, true),
            "FXC (WGPU_DX12_COMPILER)"
        );
        assert_eq!(
            dx12_compiler_log_label(
                false,
                &wgpu::Dx12Compiler::DynamicDxc {
                    dxc_path: "custom/dxcompiler.dll".to_owned(),
                },
                false,
            ),
            "DXC (custom/dxcompiler.dll, WGPU_DX12_COMPILER)"
        );
        assert_eq!(
            dx12_compiler_log_label(false, &wgpu::Dx12Compiler::Auto, true),
            "DXC (dxcompiler.dll beside the game)"
        );
        assert_eq!(
            dx12_compiler_log_label(false, &wgpu::Dx12Compiler::Auto, false),
            "FXC: no dxcompiler.dll beside the game"
        );
    }

    #[test]
    fn format_shader_refusal_appends_compilation_messages() {
        assert_eq!(
            super::format_shader_refusal("validation error", &[]),
            "validation error"
        );
        let messages = [
            wgpu::CompilationMessage {
                message: "\nstorage buffer not allowed\n".to_owned(),
                message_type: wgpu::CompilationMessageType::Error,
                location: Some(wgpu::SourceLocation {
                    line_number: 3,
                    line_position: 12,
                    offset: 42,
                    length: 7,
                }),
            },
            wgpu::CompilationMessage {
                message: "deprecated feature".to_owned(),
                message_type: wgpu::CompilationMessageType::Warning,
                location: None,
            },
        ];
        assert_eq!(
            super::format_shader_refusal("validation error", &messages),
            "validation error; shader compilation info: error at 3:12: storage buffer not allowed | warning: deprecated feature"
        );
    }

    /// An Intel card found through Vulkan is asked for through DirectX 12
    /// where the start may ask for DirectX 12 at all; another vendor's card,
    /// or one found through DirectX 12 already, is kept.
    #[test]
    fn an_intel_card_on_vulkan_is_asked_for_through_directx_12() {
        use super::{INTEL_VENDOR, prefer_dx12_for};
        use wgpu::Backend::{Dx12, Vulkan};
        assert!(prefer_dx12_for(
            Vulkan,
            INTEL_VENDOR,
            wgpu::Backends::PRIMARY
        ));
        assert!(!prefer_dx12_for(Vulkan, 0x10de, wgpu::Backends::PRIMARY));
        assert!(!prefer_dx12_for(
            Dx12,
            INTEL_VENDOR,
            wgpu::Backends::PRIMARY
        ));
        assert!(!prefer_dx12_for(
            Vulkan,
            INTEL_VENDOR,
            wgpu::Backends::VULKAN
        ));
    }

    #[test]
    fn default_windows_starts_probe_vulkan_before_building_dx12() {
        use wgpu::Backends;

        let (apis, ()) = super::startup_surface(Backends::PRIMARY, true, false, |apis| {
            assert_eq!(apis, Backends::VULKAN);
            Ok(())
        })
        .unwrap();
        assert_eq!(apis, Backends::VULKAN);
    }

    #[test]
    fn automatic_windows_start_recovers_from_a_missing_vulkan_surface() {
        use wgpu::Backends;

        let mut tried = Vec::new();
        let (apis, surface) = super::startup_surface(Backends::PRIMARY, true, false, |apis| {
            tried.push(apis);
            if apis == Backends::VULKAN {
                anyhow::bail!("no Vulkan surface");
            }
            Ok("DX12 surface")
        })
        .unwrap();
        assert_eq!(tried, [Backends::VULKAN, Backends::DX12]);
        assert_eq!(apis, Backends::DX12);
        assert_eq!(surface, "DX12 surface");
    }

    #[test]
    fn a_missing_vulkan_adapter_keeps_directx_software_as_a_last_resort() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu};
        let hardware = |kind: &wgpu::DeviceType| *kind != Cpu;
        let missing = ("Vulkan", 1, Err("no adapter"));
        let software = ("Vulkan", 1, Ok::<_, &str>(Cpu));
        let warp = ("DX12", 2, Cpu);
        let card = ("DX12", 2, DiscreteGpu);

        // Without an FXC or OpenGL card, the selected tuple is the final one.
        assert_eq!(
            super::select_fallback_adapter(missing, Some(warp), hardware),
            ("DX12", 2, Ok(Cpu))
        );
        assert_eq!(
            super::select_fallback_adapter(software, Some(warp), hardware),
            software
        );
        assert_eq!(
            super::select_fallback_adapter(software, Some(card), hardware),
            ("DX12", 2, Ok(DiscreteGpu))
        );
        assert_eq!(
            super::select_fallback_adapter(missing, None, hardware),
            missing
        );
    }

    #[test]
    fn a_failed_directx_surface_reports_both_attempts() {
        use wgpu::Backends;

        let mut tried = Vec::new();
        let error = super::startup_surface::<()>(Backends::PRIMARY, true, false, |apis| {
            tried.push(apis);
            if apis == Backends::VULKAN {
                anyhow::bail!("missing driver");
            }
            anyhow::bail!("missing surface")
        })
        .unwrap_err();
        assert_eq!(tried, [Backends::VULKAN, Backends::DX12]);
        let message = format!("{error:#}");
        assert!(message.contains("missing driver") && message.contains("missing surface"));
    }

    #[test]
    fn surface_failure_keeps_explicit_backends_and_non_windows_defaults() {
        use wgpu::Backends;

        for (backends, windows, env_override) in [
            (Backends::VULKAN, true, false),
            (Backends::DX12, true, false),
            (Backends::PRIMARY, true, true),
            (Backends::PRIMARY, false, false),
        ] {
            let mut tried = Vec::new();
            let result = super::startup_surface::<()>(backends, windows, env_override, |apis| {
                tried.push(apis);
                anyhow::bail!("no surface")
            });
            assert!(result.is_err());
            assert_eq!(tried, [backends]);
        }
    }

    #[test]
    fn shared_memory_graphics_get_smaller_texture_pages_outside_metal() {
        use wgpu::Backend::{Dx12, Metal, Vulkan};
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        assert_eq!(requested_texture_dim(Dx12, IntegratedGpu, 16_384), 8_192);
        assert_eq!(requested_texture_dim(Vulkan, Cpu, 16_384), 8_192);
        assert_eq!(requested_texture_dim(Dx12, DiscreteGpu, 16_384), 16_384);
        assert_eq!(requested_texture_dim(Metal, IntegratedGpu, 16_384), 16_384);
        // The adapter's own limit still bounds every request.
        assert_eq!(requested_texture_dim(Dx12, IntegratedGpu, 4_096), 4_096);
        assert_eq!(requested_texture_dim(Dx12, DiscreteGpu, 32_768), 16_384);
    }

    #[test]
    #[ignore = "requires a wgpu adapter for hidden capture frame readback"]
    fn hidden_capture_frame_renders_reads_back_and_resizes_without_a_swapchain() {
        use crate::render::frame_readback::PendingTextureReadback;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        }))
        .expect("hidden capture regression requires a GPU adapter");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request hidden capture regression device");
        let mut config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            width: 2,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        let mut target = CaptureTarget::new(&device, &config);
        let render =
            |target: &CaptureTarget, config: &wgpu::SurfaceConfiguration, color: wgpu::Color| {
                let frame = target.frame();
                assert!(frame.surface.is_none());
                assert_eq!(frame.texture.format(), config.format);
                assert_eq!(frame.texture.usage(), config.usage);
                assert_eq!(frame.texture.width(), config.width);
                assert_eq!(frame.texture.height(), config.height);
                let view = frame.texture.create_view(&Default::default());
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Hidden capture production frame regression"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }
                let pending = PendingTextureReadback::encode(
                    &device,
                    &mut encoder,
                    &frame.texture,
                    config.format,
                    config.width,
                    config.height,
                )
                .expect("read back the actual capture frame");
                let submission = queue.submit([encoder.finish()]);
                frame.present(&queue);
                pending
                    .finish(&device, submission, std::time::Duration::from_secs(10))
                    .expect("finish hidden frame readback")
            };
        assert_eq!(
            render(&target, &config, wgpu::Color::RED),
            [0, 0, 255, 255, 0, 0, 255, 255]
        );
        (config.width, config.height) = (1, 2);
        target.resize(&device, &config);
        assert_eq!(
            render(&target, &config, wgpu::Color::BLUE),
            [255, 0, 0, 255, 255, 0, 0, 255]
        );
    }
    #[test]
    fn block_on_sleeps_until_another_thread_wakes_the_future() {
        let ready = Arc::new(AtomicBool::new(false));
        let mut spawned = false;
        let output = block_on(std::future::poll_fn(|context| {
            if ready.load(Ordering::Acquire) {
                return Poll::Ready(7);
            }
            if !spawned {
                spawned = true;
                let (ready, waker) = (Arc::clone(&ready), context.waker().clone());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    ready.store(true, Ordering::Release);
                    waker.wake();
                });
            }
            Poll::Pending
        }));
        assert_eq!(output, 7);
    }
}
