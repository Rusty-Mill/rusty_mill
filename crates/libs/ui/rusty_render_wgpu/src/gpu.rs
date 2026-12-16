//! The device side: pipelines, the glyph atlas texture, image textures and
//! one instance buffer, drawn in paint order.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusty_render::paint::CLEAR;
use rusty_render::{Pixmap, Scene, UiText};

use crate::Error;
use crate::atlas::Atlas;
use crate::batch::{self, Batch, Kind, STRIDE};

const ATLAS: u32 = 1024;
/// The longest a readback may take, polling and mapping together. A driver
/// that never finishes is an [`Error::Timeout`], not a frozen caller.
const READBACK_BUDGET: Duration = Duration::from_secs(2);
const SHADER: &str = include_str!("shader.wgsl");

/// What a render target may be: the two formats the shader's blend is exact on.
fn supported(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
    )
}

/// An image's texture. It holds the pixels so their address, the cache key,
/// is not reused while it is cached.
struct Picture {
    _pixels: Arc<[u32]>,
    bind: wgpu::BindGroup,
    used: bool,
}

/// A scene renderer on one device.
pub struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    view: wgpu::Buffer,
    view_bind: wgpu::BindGroup,
    quad: wgpu::RenderPipeline,
    glyph: wgpu::RenderPipeline,
    image: wgpu::RenderPipeline,
    atlas_tex: wgpu::Texture,
    atlas_bind: wgpu::BindGroup,
    image_layout: wgpu::BindGroupLayout,
    atlas: Atlas,
    pictures: HashMap<(usize, usize, usize), Picture>,
    instances: wgpu::Buffer,
    lost: Arc<AtomicBool>,
    fault: Arc<Mutex<Option<String>>>,
}

/// The value `rx` receives, while `poll` drives the device in slices of at
/// most 10 ms, or [`Error::Timeout`] once `budget` has gone.
fn wait_for<T>(
    rx: &Receiver<T>,
    budget: Duration,
    mut poll: impl FnMut(Duration) -> Result<(), Error>,
) -> Result<T, Error> {
    let end = Instant::now() + budget;
    loop {
        match rx.try_recv() {
            Ok(v) => return Ok(v),
            Err(TryRecvError::Disconnected) => {
                return Err(Error::Device("the readback was dropped".into()));
            }
            Err(TryRecvError::Empty) => {}
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Timeout);
        }
        poll(left.min(Duration::from_millis(10)))?;
    }
}

fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    }
}

fn texture(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn instance_buffer(device: &wgpu::Device, len: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: len.max(STRIDE).next_power_of_two() as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Gpu {
    /// A renderer drawing into `format` targets (`Rgba8Unorm` or
    /// `Bgra8Unorm`) on `device`.
    ///
    /// Installs the device's lost and uncaptured-error handlers, which would
    /// otherwise panic; [`Gpu::render`] reports them as errors instead.
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Result<Self, Error> {
        if !supported(format) {
            return Err(Error::Format(format));
        }
        let lost = Arc::new(AtomicBool::new(false));
        let fault = Arc::new(Mutex::new(None));
        let flag = Arc::clone(&lost);
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::SeqCst));
        let slot = Arc::clone(&fault);
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            if let Ok(mut slot) = slot.lock() {
                slot.get_or_insert_with(|| e.to_string());
            }
        }));

        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                visibility: wgpu::ShaderStages::VERTEX,
                ..layout_entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                )
            }],
        });
        let view_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view.as_entire_binding(),
            }],
        });
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[layout_entry(
                0,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[layout_entry(
                1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )],
        });
        let atlas_tex = texture(
            &device,
            (ATLAS, ATLAS),
            wgpu::TextureFormat::R8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let atlas_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &atlas_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &atlas_tex.create_view(&Default::default()),
                ),
            }],
        });

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let pipeline = |entry: &str, group1: Option<&wgpu::BindGroupLayout>| {
            let layouts = [Some(&view_layout), group1];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: if group1.is_some() {
                    &layouts
                } else {
                    &layouts[..1]
                },
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: STRIDE as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let (quad, glyph, image) = (
            pipeline("fs_quad", None),
            pipeline("fs_glyph", Some(&atlas_layout)),
            pipeline("fs_image", Some(&image_layout)),
        );
        let instances = instance_buffer(&device, 64 * STRIDE);
        Ok(Self {
            device,
            queue,
            format,
            view,
            view_bind,
            quad,
            glyph,
            image,
            atlas_tex,
            atlas_bind,
            image_layout,
            atlas: Atlas::new(ATLAS),
            pictures: HashMap::new(),
            instances,
            lost,
            fault,
        })
    }

    /// Whether the device has been lost. A lost renderer draws nothing more:
    /// make a new one, or use the CPU backend.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    /// The first device error since the last call.
    fn take_fault(&self) -> Option<String> {
        self.fault.lock().ok()?.take()
    }

    fn check(&self) -> Result<(), Error> {
        if self.is_lost() {
            return Err(Error::Lost);
        }
        match self.take_fault() {
            Some(e) => Err(Error::Device(e)),
            None => Ok(()),
        }
    }

    /// The scene as instances, with its new glyphs uploaded. The atlas is
    /// emptied and the scene tried once more when it fills.
    fn prepare(&mut self, scene: &Scene, text: &mut UiText) -> Result<Batch, Error> {
        let batch = match batch::build(scene, text, &mut self.atlas) {
            Some(b) => b,
            None => {
                self.atlas.reset();
                match batch::build(scene, text, &mut self.atlas) {
                    Some(b) => b,
                    None => {
                        // Slots were reserved for glyphs never uploaded: forget them.
                        self.atlas.reset();
                        return Err(Error::AtlasFull);
                    }
                }
            }
        };
        for (slot, glyph) in &batch.uploads {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: slot.x,
                        y: slot.y,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &glyph.coverage,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(glyph.width as u32),
                    rows_per_image: Some(glyph.height as u32),
                },
                wgpu::Extent3d {
                    width: glyph.width as u32,
                    height: glyph.height as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
        Ok(batch)
    }

    /// Bind groups for the batch's images, uploading those not seen before
    /// and dropping those no longer used.
    fn pictures(&mut self, batch: &Batch) -> Result<Vec<(usize, usize, usize)>, Error> {
        let max = self.device.limits().max_texture_dimension_2d as usize;
        for p in self.pictures.values_mut() {
            p.used = false;
        }
        let mut keys = Vec::with_capacity(batch.images.len());
        for img in &batch.images {
            let rows = img.pixels.len() / img.width;
            if img.width > max || rows > max {
                return Err(Error::TooLarge { what: "image", max });
            }
            let key = (img.pixels.as_ptr() as usize, img.pixels.len(), img.width);
            keys.push(key);
            if let Some(p) = self.pictures.get_mut(&key) {
                p.used = true;
                continue;
            }
            let tex = texture(
                &self.device,
                (img.width as u32, rows as u32),
                wgpu::TextureFormat::R32Uint,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            );
            let used = &img.pixels[..img.width * rows];
            let bytes: Vec<u8> = used.iter().flat_map(|p| p.to_ne_bytes()).collect();
            self.queue.write_texture(
                tex.as_image_copy(),
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(img.width as u32 * 4),
                    rows_per_image: Some(rows as u32),
                },
                wgpu::Extent3d {
                    width: img.width as u32,
                    height: rows as u32,
                    depth_or_array_layers: 1,
                },
            );
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.image_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &tex.create_view(&Default::default()),
                    ),
                }],
            });
            let picture = Picture {
                _pixels: Arc::clone(&img.pixels),
                bind,
                used: true,
            };
            self.pictures.insert(key, picture);
        }
        self.pictures.retain(|_, p| p.used);
        Ok(keys)
    }

    /// Draw `scene` over `target`, `size` px, first clearing it to `clear`
    /// (`0xRRGGBB`, opaque) or, with `None`, to nothing at all.
    pub fn render(
        &mut self,
        scene: &Scene,
        text: &mut UiText,
        target: &wgpu::TextureView,
        size: (u32, u32),
        clear: Option<u32>,
    ) -> Result<(), Error> {
        self.check()?;
        let batch = self.prepare(scene, text)?;
        let keys = self.pictures(&batch)?;
        if batch.bytes.len() > self.instances.size() as usize {
            self.instances = instance_buffer(&self.device, batch.bytes.len());
        }
        if !batch.bytes.is_empty() {
            self.queue.write_buffer(&self.instances, 0, &batch.bytes);
        }
        let dims: Vec<u8> = [size.0 as f32, size.1 as f32, 0.0, 0.0]
            .iter()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        self.queue.write_buffer(&self.view, 0, &dims);

        let c = |s: u32| clear.map_or(0.0, |c| f64::from((c >> s) & 0xff) / 255.0);
        let colour = wgpu::Color {
            r: c(16),
            g: c(8),
            b: c(0),
            a: f64::from(u8::from(clear.is_some())),
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(colour),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.view_bind, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            for run in &batch.runs {
                match run.kind {
                    Kind::Quad => pass.set_pipeline(&self.quad),
                    Kind::Glyph => {
                        pass.set_pipeline(&self.glyph);
                        pass.set_bind_group(1, &self.atlas_bind, &[]);
                    }
                    Kind::Image(i) => {
                        pass.set_pipeline(&self.image);
                        pass.set_bind_group(1, &self.pictures[&keys[i]].bind, &[]);
                    }
                }
                pass.draw(0..6, run.start..run.end);
            }
        }
        self.queue.submit([enc.finish()]);
        self.check()
    }

    /// `scene` drawn offscreen and read back: what [`Scene::paint`] would
    /// leave on a [`Pixmap`] cleared to `bg` (`None`: [`Pixmap::clear`]),
    /// to within a level of rounding.
    pub fn paint(
        &mut self,
        scene: &Scene,
        text: &mut UiText,
        size: (usize, usize),
        bg: Option<u32>,
    ) -> Result<Pixmap, Error> {
        let (w, h) = size;
        let max = self.device.limits().max_texture_dimension_2d as usize;
        if w == 0 || h == 0 || w > max || h > max {
            return Err(Error::TooLarge {
                what: "target",
                max,
            });
        }
        let target = texture(
            &self.device,
            (w as u32, h as u32),
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        self.render(
            scene,
            text,
            &target.create_view(&Default::default()),
            (w as u32, h as u32),
            bg,
        )?;
        let row = (w * 4).next_multiple_of(256);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row as u32),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let poll = |slice: Duration| {
            let wait = wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(slice),
            };
            match self.device.poll(wait) {
                Ok(_) | Err(wgpu::PollError::Timeout) => Ok(()),
                Err(e) => Err(Error::Device(e.to_string())),
            }
        };
        wait_for(&rx, READBACK_BUDGET, poll)?.map_err(|e| Error::Device(e.to_string()))?;
        let data = buf
            .slice(..)
            .get_mapped_range()
            .map_err(|e| Error::Device(e.to_string()))?;
        let bgra = self.format == wgpu::TextureFormat::Bgra8Unorm;
        let mut out = if bg.is_some() {
            Pixmap::new(w, h, 0)
        } else {
            Pixmap::clear(w, h)
        };
        for (y, line) in out.pixels_mut().chunks_mut(w).enumerate() {
            for (x, px) in line.iter_mut().enumerate() {
                let p = &data[y * row + x * 4..y * row + x * 4 + 4];
                let (r, b) = if bgra { (p[2], p[0]) } else { (p[0], p[2]) };
                *px = if bg.is_none() && p[3] == 0 {
                    CLEAR
                } else {
                    u32::from(r) << 16 | u32::from(p[1]) << 8 | u32::from(b)
                };
            }
        }
        drop(data);
        buf.unmap();
        self.check()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// A readback that never completes: the wait ends at its budget.
    #[test]
    fn a_readback_that_never_completes_times_out() {
        let (_tx, rx) = channel::<u8>();
        let start = Instant::now();
        let mut polls = 0;
        let r = wait_for(&rx, Duration::from_millis(50), |slice| {
            polls += 1;
            std::thread::sleep(slice);
            Ok(())
        });
        assert!(matches!(r, Err(Error::Timeout)), "{:?}", r.err());
        assert!(polls > 1, "it kept polling until the budget");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_readback_that_completes_is_returned() {
        let (tx, rx) = channel();
        let r = wait_for(&rx, Duration::from_secs(1), |_| {
            tx.send(7u8).map_err(|e| Error::Device(e.to_string()))
        });
        assert!(matches!(r, Ok(7)));
    }

    #[test]
    fn a_dropped_callback_is_an_error_not_a_wait() {
        let (tx, rx) = channel::<u8>();
        drop(tx);
        let r = wait_for(&rx, Duration::from_secs(1), |_| Ok(()));
        assert!(matches!(r, Err(Error::Device(_))));
    }
}
