//! The WebGPU rung of the Mill Board page (card #1834, D1146).
//!
//! The page loads this module only when `navigator.gpu` exists and falls back
//! to the CPU module (`rusty_board_web`) when [`Board::create`] fails, so a
//! browser or a machine without WebGPU costs nothing. The host is the CPU
//! module's own: the same tab, keys and reads. Only the drawing differs: the
//! scene goes to `rusty_render_wgpu` and onto the canvas. The page keeps the
//! token and does the fetching, as there.
//!
//! The crate is empty off wasm32.
#![cfg(target_arch = "wasm32")]
#![deny(unsafe_code)]

use rusty_board_web::{Ask, Host, Key};
use rusty_render_wgpu::{Gpu, Presented, Presenter};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

/// Page background behind the columns (`0xRRGGBB`), the Wheelhouse dark.
const CLEAR: u32 = 0x0e1013;

fn js(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

/// The board on a WebGPU canvas. Mirrors the CPU module's functions.
#[wasm_bindgen]
pub struct Board {
    /// Kept alive: the browser loses the device when the instance is dropped.
    _instance: wgpu::Instance,
    host: Host,
    gpu: Gpu,
    present: Presenter,
    pending: Option<Ask>,
}

#[wasm_bindgen]
impl Board {
    /// Take `canvas`, a fresh one: a canvas that has given a WebGPU context
    /// cannot give a 2D one, so the page makes a new canvas for the CPU rung
    /// when this fails. The fonts are the page's fetched TrueType files.
    pub async fn create(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
        regular: Vec<u8>,
        medium: Vec<u8>,
    ) -> Result<Board, JsError> {
        let host =
            Host::new(&regular, &medium).ok_or_else(|| js("the interface font is broken"))?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(js)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(js)?;
        let (device, queue) = adapter
            .request_device(&Default::default())
            .await
            .map_err(js)?;
        let present = Presenter::new(surface, &adapter, &device, (width, height)).map_err(js)?;
        let gpu = Gpu::new(device, queue, present.format()).map_err(js)?;
        Ok(Board {
            _instance: instance,
            host,
            gpu,
            present,
            pending: None,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32, scale_milli: u32) {
        self.present.resize(&self.gpu, (width, height));
        self.host
            .resize(width as f32, height as f32, scale_milli as f32 / 1000.0);
    }

    pub fn start(&mut self) {
        self.host.start();
    }

    pub fn poll(&mut self) {
        self.host.poll();
    }

    /// `false` for a key the page may not send.
    pub fn key(&mut self, code: u32) -> bool {
        let Some(key) = Key::from_code(code) else {
            return false;
        };
        self.host.key(key);
        true
    }

    pub fn reply(&mut self, seq: u32, ok: bool, body: &str) {
        self.host.reply(seq, if ok { Ok(body) } else { Err(body) });
    }

    /// The number of the next read to make, 0 for none; then [`Board::ask_op`]
    /// and [`Board::ask_args`] say what it is.
    pub fn ask(&mut self) -> u32 {
        self.pending = self.host.take_ask();
        self.pending.as_ref().map_or(0, |a| a.seq)
    }

    /// The operation of the last [`Board::ask`].
    pub fn ask_op(&self) -> String {
        self.pending
            .as_ref()
            .map(|a| a.op.to_owned())
            .unwrap_or_default()
    }

    /// The JSON arguments of the last [`Board::ask`], empty for none.
    pub fn ask_args(&self) -> String {
        self.pending
            .as_ref()
            .and_then(|a| a.args.clone())
            .unwrap_or_default()
    }

    /// What is on screen as JSON, for the page's hidden accessibility mirror.
    pub fn mirror(&self) -> String {
        self.host.mirror()
    }

    /// Draw if anything changed; `true` when a frame went to the screen. An
    /// error means the GPU or surface is gone: the page falls back to the CPU
    /// rung.
    pub fn frame(&mut self) -> Result<bool, JsError> {
        let Some((scene, _, text)) = self.host.scene() else {
            return Ok(false);
        };
        match self
            .present
            .present(&mut self.gpu, &scene, text, CLEAR)
            .map_err(js)?
        {
            Presented::Shown => Ok(true),
            Presented::Skipped => {
                self.host.invalidate();
                Ok(false)
            }
        }
    }
}
