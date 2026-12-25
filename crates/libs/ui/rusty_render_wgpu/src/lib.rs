//! The wgpu backend for [`rusty_render`] scenes.
//!
//! A [`Scene`](rusty_render::Scene) is a flat list of quads, borders, text
//! runs, images and glass. [`Gpu`] draws one with WGSL pipelines (quad, glyph,
//! image, glass) in paint order, with glyph bitmaps in a shelf-packed atlas. Shapes
//! are covered by the same distance maths as the CPU backend, and glyphs and
//! images are read texel for texel, so a frame matches
//! [`Scene::paint`](rusty_render::Scene::paint) to within a level of rounding.
//!
//! Failure is a value: no adapter, a lost device or surface and a full atlas
//! come back as an [`Error`], and the caller keeps drawing with the CPU
//! backend. Nothing here installs a panic.

mod atlas;
mod batch;
mod gpu;
mod present;
mod quality;

pub use gpu::{Gpu, Stats};
pub use present::{Presented, Presenter};
pub use quality::{Governor, Quality};
/// Which backends [`Gpu::headless`] may use.
pub use wgpu::Backends;

use std::fmt;

/// Why the GPU could not draw.
#[derive(Debug)]
pub enum Error {
    /// No adapter on this machine (or none of the backends asked for).
    NoAdapter,
    /// The adapter would not make a device.
    Device(String),
    /// The device was lost: make a new [`Gpu`].
    Lost,
    /// The window surface was lost: make a new one.
    SurfaceLost,
    /// The surface cannot be drawn to.
    Surface(String),
    /// A render target of this format is not supported.
    Format(wgpu::TextureFormat),
    /// The GPU did not finish reading a frame back within its time limit.
    Timeout,
    /// One frame has more glyph area than the atlas holds.
    AtlasFull,
    /// A target or image is larger than the device's texture limit.
    TooLarge { what: &'static str, max: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter => f.write_str("no GPU adapter"),
            Self::Device(e) => write!(f, "GPU device error: {e}"),
            Self::Lost => f.write_str("the GPU device was lost"),
            Self::SurfaceLost => f.write_str("the window surface was lost"),
            Self::Surface(e) => write!(f, "window surface: {e}"),
            Self::Format(t) => write!(f, "unsupported target format {t:?}"),
            Self::Timeout => f.write_str("the GPU did not finish in time"),
            Self::AtlasFull => f.write_str("a frame's glyphs do not fit the atlas"),
            Self::TooLarge { what, max } => write!(f, "{what} is over the {max} px texture limit"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(not(target_arch = "wasm32"))]
impl Gpu {
    /// A renderer with no window, on the first adapter of `backends`, drawing
    /// `Rgba8Unorm` targets. `Err(NoAdapter)` is how a machine with no GPU
    /// says so.
    pub fn headless(backends: wgpu::Backends) -> Result<Self, Error> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .map_err(|_| Error::NoAdapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| Error::Device(e.to_string()))?;
        let mut gpu = Self::new(device, queue, wgpu::TextureFormat::Rgba8Unorm)?;
        gpu.set_adapter(&adapter.get_info());
        Ok(gpu)
    }

    /// Whether the adapter is a software rasteriser (lavapipe, WARP), so the
    /// CPU does the drawing: only [`Self::headless`] knows, else `false`.
    pub fn is_software(&self) -> bool {
        self.software
    }

    /// The adapter's name and backend, e.g. `AMD Radeon RX 7800 XT (Dx12)`,
    /// for a log line; `unknown` until an adapter set it.
    pub fn adapter_name(&self) -> &str {
        &self.adapter
    }

    /// Records what `info` says: the name and backend, and whether it is software.
    pub(crate) fn set_adapter(&mut self, info: &wgpu::AdapterInfo) {
        self.software = info.device_type == wgpu::DeviceType::Cpu;
        self.adapter = format!("{} ({:?})", info.name, info.backend);
    }
}
