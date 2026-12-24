//! Presenting to a window: configure, acquire, draw, show, and the surface
//! states a window goes through (resized, covered, lost).

use rusty_render::{Scene, UiText};

use crate::{Error, Gpu};

/// What a [`Presenter::present`] call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// The frame is on screen.
    Shown,
    /// Nothing was drawn (the window is covered, or was just reconfigured):
    /// draw again on the next redraw.
    Skipped,
}

/// A window surface and its configuration.
pub struct Presenter {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Presenter {
    /// Configure `surface` for `adapter` and `device` at `size` px, in a
    /// format [`Gpu::new`] takes. Make the `Gpu` with [`Presenter::format`].
    pub fn new(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        size: (u32, u32),
    ) -> Result<Self, Error> {
        let mut config = surface
            .get_default_config(adapter, size.0.max(1), size.1.max(1))
            .ok_or_else(|| Error::Surface("the adapter cannot present to it".into()))?;
        // Plain 8-bit formats: the shader blends in the colours' own space.
        config.format = surface
            .get_capabilities(adapter)
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .ok_or_else(|| Error::Surface("it offers no 8-bit non-sRGB format".into()))?;
        surface.configure(device, &config);
        Ok(Self { surface, config })
    }

    /// A renderer and its presenter for `window` (anything wgpu takes as a
    /// surface target, such as an `Arc<winit::window::Window>`), `size` px, on
    /// the first adapter of `backends` that can present to it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn for_window(
        window: impl Into<wgpu::SurfaceTarget<'static>>,
        size: (u32, u32),
        backends: wgpu::Backends,
    ) -> Result<(Self, Gpu), Error> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(window)
            .map_err(|e| Error::Surface(e.to_string()))?;
        let options = wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        };
        let adapter =
            pollster::block_on(instance.request_adapter(&options)).map_err(|_| Error::NoAdapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| Error::Device(e.to_string()))?;
        let presenter = Self::new(surface, &adapter, &device, size)?;
        let mut gpu = Gpu::new(device, queue, presenter.format())?;
        gpu.software = adapter.get_info().device_type == wgpu::DeviceType::Cpu;
        Ok((presenter, gpu))
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// The window is now `size` px.
    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) {
        self.config.width = size.0.max(1);
        self.config.height = size.1.max(1);
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Draw `scene` over `clear` (`0xRRGGBB`) and show it.
    ///
    /// A covered or outdated surface is not an error: it is [`Presented::Skipped`]
    /// (an outdated one is reconfigured first). A lost surface or device is:
    /// the caller makes new ones or falls back to the CPU backend.
    pub fn present(
        &mut self,
        gpu: &mut Gpu,
        scene: &Scene,
        text: &mut UiText,
        clear: u32,
    ) -> Result<Presented, Error> {
        use wgpu::CurrentSurfaceTexture as T;
        let (frame, stale) = match self.surface.get_current_texture() {
            T::Success(t) => (t, false),
            T::Suboptimal(t) => (t, true),
            T::Timeout | T::Occluded => return Ok(Presented::Skipped),
            T::Outdated => {
                self.surface.configure(&gpu.device, &self.config);
                return Ok(Presented::Skipped);
            }
            T::Lost => {
                return Err(if gpu.is_lost() {
                    Error::Lost
                } else {
                    Error::SurfaceLost
                });
            }
            T::Validation => return Err(Error::Surface("validation error".into())),
        };
        let view = frame.texture.create_view(&Default::default());
        let size = (self.config.width, self.config.height);
        gpu.render(scene, text, &view, size, Some(clear))?;
        gpu.queue.present(frame);
        if stale {
            self.surface.configure(&gpu.device, &self.config);
        }
        Ok(Presented::Shown)
    }
}
