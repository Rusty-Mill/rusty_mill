//! The GPU presenter: a [`Frame`] drawn by `rusty_render_wgpu` onto the
//! window's surface. Plug it into [`crate::shell::App::present`] in place of
//! the CPU presenter; when it fails (no adapter, a lost device or surface) the
//! app keeps the CPU one.

use std::sync::Arc;

use rusty_render::{Frame, UiText};
use rusty_render_wgpu::{Backends, Error, Gpu, Presented, Presenter};
use winit::window::Window;

/// Shows frames in one window with the GPU.
pub struct GpuPresenter {
    presenter: Presenter,
    gpu: Gpu,
    /// The colour under the scene (`0x00RRGGBB`).
    clear: u32,
    size: (u32, u32),
}

impl GpuPresenter {
    /// The first adapter (any backend) that can present to `window`.
    pub fn new(window: Arc<Window>, clear: u32) -> Result<Self, Error> {
        let size = Self::size(&window);
        let (presenter, gpu) = Presenter::for_window(window, size, Backends::all())?;
        Ok(Self {
            presenter,
            gpu,
            clear,
            size,
        })
    }

    fn size(window: &Window) -> (u32, u32) {
        let s = window.inner_size();
        (s.width.max(1), s.height.max(1))
    }

    /// Whether the adapter is a software rasteriser, so the CPU presenter is
    /// the better choice.
    pub fn is_software(&self) -> bool {
        self.gpu.is_software()
    }

    /// The adapter's name and backend, for a log line.
    pub fn adapter_name(&self) -> &str {
        self.gpu.adapter_name()
    }

    /// Draw `frame` over the clear colour and show it. [`Presented::Skipped`]
    /// (covered, or just reconfigured) means draw again on the next redraw.
    pub fn present(
        &mut self,
        window: &Window,
        frame: &Frame,
        font: &mut UiText,
    ) -> Result<Presented, Error> {
        let size = Self::size(window);
        if size != self.size {
            self.presenter.resize(&self.gpu, size);
            self.size = size;
        }
        self.presenter
            .present(&mut self.gpu, &frame.scene, font, self.clear)
    }
}
