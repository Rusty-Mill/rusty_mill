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
use crate::batch::{self, Batch, Kind, REACH, STRIDE};
use crate::quality::{Governor, Quality};

const ATLAS: u32 = 1024;
/// The longest a readback may take, polling and mapping together. A driver
/// that never finishes is an [`Error::Timeout`], not a frozen caller.
const READBACK_BUDGET: Duration = Duration::from_secs(2);
const SHADER: &str = include_str!("shader.wgsl");
const POST: &str = include_str!("post.wgsl");
/// Blur levels below the scene: a half, a quarter and an eighth of its size.
const LEVELS: usize = 3;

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

/// What glass needs at one frame size: the scene drawn offscreen, a chain of
/// half-size copies of it for blurring, and the bind groups that read them.
struct Targets {
    size: (u32, u32),
    scene: wgpu::Texture,
    /// A full-size copy of the scene around the glass, for blur 0.
    back: wgpu::Texture,
    levels: Vec<wgpu::Texture>,
    /// Step `n` reads level `n - 1` (the scene for 1) and writes level `n`.
    steps: Vec<wgpu::BindGroup>,
    glass_bind: wgpu::BindGroup,
    blit_bind: wgpu::BindGroup,
}

/// What a frame cost, counted rather than timed, so two builds can be
/// compared exactly: render passes, draw calls, offscreen copies, bytes of
/// instances uploaded and textures and buffers created while drawing it (per-frame views and
/// bind groups are not counted).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub passes: u32,
    pub draws: u32,
    pub copies: u32,
    pub instance_bytes: u32,
    pub allocations: u32,
}

/// A scene renderer on one device.
pub struct Gpu {
    /// The adapter is a software rasteriser (lavapipe, WARP): the CPU draws.
    pub(crate) software: bool,
    /// The adapter's name and backend, for a log line (`unknown` until set).
    pub(crate) adapter: String,
    stats: Stats,
    allocs: u32,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    view: wgpu::Buffer,
    view_bind: wgpu::BindGroup,
    quad: wgpu::RenderPipeline,
    glyph: wgpu::RenderPipeline,
    image: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    glass_layout: wgpu::BindGroupLayout,
    post_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    targets: Option<Targets>,
    quality: Quality,
    governor: Governor,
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

/// A render pass over `view` with one colour attachment.
fn pass_over<'e>(
    enc: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
    .forget_lifetime()
}

/// The box `[x0, y0, x1, y1]` around every instance of `run` (an instance
/// starts with its rect: x, y, w, h).
fn glass_bounds(bytes: &[u8], run: batch::Run) -> [f32; 4] {
    let float = |at: usize| {
        let b = &bytes[at..at + 4];
        f32::from_ne_bytes([b[0], b[1], b[2], b[3]])
    };
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for n in run.start as usize..run.end as usize {
        let at = n * STRIDE;
        let (x, y) = (float(at), float(at + 4));
        let (w, h) = (float(at + 8), float(at + 12));
        out = [
            out[0].min(x),
            out[1].min(y),
            out[2].max(x + w),
            out[3].max(y + h),
        ];
    }
    out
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
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
        let filterable = |binding| {
            layout_entry(
                binding,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let sampler_entry = |binding| {
            layout_entry(
                binding,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            )
        };
        let glass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                filterable(2),
                filterable(3),
                sampler_entry(4),
                filterable(5),
            ],
        });
        // Group 0 of the full-window passes: the step's texel size, the source, a sampler.
        let post_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                layout_entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                filterable(1),
                sampler_entry(2),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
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
        let pipeline = |entry: &str,
                        group1: Option<&wgpu::BindGroupLayout>,
                        blend: Option<wgpu::BlendState>| {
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
                        blend,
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
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);
        let (quad, glyph, image, glass) = (
            pipeline("fs_quad", None, over),
            pipeline("fs_glyph", Some(&atlas_layout), over),
            pipeline("fs_image", Some(&image_layout), over),
            // Glass writes the finished pixel, backdrop included: no blending.
            pipeline("fs_glass", Some(&glass_layout), None),
        );
        let post_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(POST.into()),
        });
        let post_layouts = [Some(&post_layout)];
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &post_layouts,
            immediate_size: 0,
        });
        let full = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&post_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &post_module,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &post_module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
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
        let (down, blit) = (full("fs_down"), full("fs_blit"));
        let instances = instance_buffer(&device, 64 * STRIDE);
        Ok(Self {
            software: false,
            adapter: String::from("unknown"),
            device,
            queue,
            format,
            view,
            view_bind,
            quad,
            glyph,
            image,
            glass,
            down,
            blit,
            glass_layout,
            post_layout,
            sampler,
            targets: None,
            stats: Stats::default(),
            allocs: 0,
            quality: Quality::Glass,
            governor: Governor::default(),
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

    /// What the last frame cost.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The quality step in force.
    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Choose how glass is drawn. Resets the slow-frame streak.
    pub fn set_quality(&mut self, quality: Quality) {
        self.quality = quality;
        self.governor.reset();
    }

    /// Tell the renderer how long a frame took. After a run of slow frames
    /// glass steps down one level (panels first, then chrome: see
    /// [`Quality`]), and the next step needs a new run; it stays down until
    /// [`Gpu::set_quality`].
    pub fn frame_took(&mut self, took: Duration) {
        if self.governor.frame(took) {
            self.quality = self.quality.lower();
            self.governor.reset();
        }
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
        let glass = self.quality.blurs();
        let extent = self.device.limits().max_texture_dimension_2d;
        let batch = match batch::build_with(scene, text, &mut self.atlas, glass, extent) {
            Some(b) => b,
            None => {
                self.atlas.reset();
                match batch::build_with(scene, text, &mut self.atlas, glass, extent) {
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
            self.allocs += 1;
        }
        self.pictures.retain(|_, p| p.used);
        Ok(keys)
    }

    /// The offscreen scene and blur chain for `size`, made again when it changes.
    fn targets(&mut self, size: (u32, u32)) -> &Targets {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            let t = self.make_targets(size);
            // Its textures (scene, back, the levels) and one uniform per post step.
            self.allocs += 2 + t.levels.len() as u32 + t.steps.len() as u32 + 1;
            self.targets = Some(t);
        }
        self.targets.as_ref().expect("just made")
    }

    fn make_targets(&self, size: (u32, u32)) -> Targets {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let scene = texture(
            &self.device,
            size,
            self.format,
            usage | wgpu::TextureUsages::COPY_SRC,
        );
        let back = texture(
            &self.device,
            size,
            self.format,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let levels: Vec<wgpu::Texture> = (1..=LEVELS as u32)
            .map(|n| {
                let s = (
                    size.0.div_ceil(1 << n).max(1),
                    size.1.div_ceil(1 << n).max(1),
                );
                texture(&self.device, s, self.format, usage)
            })
            .collect();
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let post = |texel: [f32; 2], src: &wgpu::Texture| {
            let bytes: Vec<u8> = [texel[0], texel[1], 0.0, 0.0]
                .iter()
                .flat_map(|v| v.to_ne_bytes())
                .collect();
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.queue.write_buffer(&buf, 0, &bytes);
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.post_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view(src)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };
        // Taps sit half a source texel off centre, so four bilinear reads average a 2x2 box.
        let steps = (0..LEVELS)
            .map(|n| {
                let (src, w, h) = if n == 0 {
                    (&scene, size.0, size.1)
                } else {
                    let s = levels[n - 1].size();
                    (&levels[n - 1], s.width, s.height)
                };
                post([0.5 / w as f32, 0.5 / h as f32], src)
            })
            .collect();
        let glass_bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.glass_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view(&levels[1])),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&view(&levels[2])),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&view(&back)),
                },
            ],
        });
        let blit_bind = post([0.0, 0.0], &scene);
        Targets {
            size,
            scene,
            back,
            levels,
            steps,
            glass_bind,
            blit_bind,
        }
    }

    /// The scene into the offscreen texture, in paint order; before each glass
    /// run a blur chain of what is behind it, then the glass over that; at the
    /// end the finished scene onto `target`.
    fn render_glass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        batch: &Batch,
        keys: &[(usize, usize, usize)],
        target: &wgpu::TextureView,
        colour: wgpu::Color,
        stats: &mut Stats,
    ) {
        let Some(t) = self.targets.as_ref() else {
            return;
        };
        let scene = t.scene.create_view(&Default::default());
        let runs = &batch.runs;
        let at = |from: usize| {
            runs[from..]
                .iter()
                .position(|r| r.kind == Kind::Glass)
                .map_or(runs.len(), |n| from + n)
        };
        let mut i = at(0);
        let mut load = wgpu::LoadOp::Clear(colour);
        let mut from = 0;
        loop {
            {
                let mut pass = pass_over(enc, &scene, load);
                stats.passes += 1;
                pass.set_bind_group(0, &self.view_bind, &[]);
                pass.set_vertex_buffer(0, self.instances.slice(..));
                self.draw_runs(
                    &mut pass,
                    &runs[from..i],
                    keys,
                    Some(&t.glass_bind),
                    t.size,
                    stats,
                );
            }
            if i >= runs.len() {
                break;
            }
            let bounds = glass_bounds(&batch.bytes, runs[i]);
            self.copy_back(enc, t, bounds, stats);
            self.blur_chain(enc, t, bounds, stats);
            // The glass run, then what follows it up to the next glass run.
            let next = at(i + 1);
            load = wgpu::LoadOp::Load;
            from = i;
            i = next;
        }
        let mut pass = pass_over(enc, target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &t.blit_bind, &[]);
        pass.draw(0..3, 0..1);
        stats.passes += 1;
        stats.draws += 1;
    }

    /// The scene around a glass shape with bounds `[x0, y0, x1, y1]`, into `back`.
    fn copy_back(
        &self,
        enc: &mut wgpu::CommandEncoder,
        t: &Targets,
        bounds: [f32; 4],
        stats: &mut Stats,
    ) {
        let lo = |v: f32, max: u32| (v - REACH).floor().clamp(0.0, max as f32) as u32;
        let hi = |v: f32, max: u32| (v + REACH).ceil().clamp(0.0, max as f32) as u32;
        let (x0, y0) = (lo(bounds[0], t.size.0), lo(bounds[1], t.size.1));
        let (x1, y1) = (hi(bounds[2], t.size.0), hi(bounds[3], t.size.1));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        stats.copies += 1;
        let at = wgpu::Origin3d { x: x0, y: y0, z: 0 };
        let copy = |texture| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: at,
            aspect: wgpu::TextureAspect::All,
        };
        enc.copy_texture_to_texture(
            copy(&t.scene),
            copy(&t.back),
            wgpu::Extent3d {
                width: x1 - x0,
                height: y1 - y0,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Half-size copies of the scene (down to an eighth), only where a glass
    /// shape with bounds `[x0, y0, x1, y1]` can read: its box and the reach of
    /// the blur and bend around it.
    fn blur_chain(
        &self,
        enc: &mut wgpu::CommandEncoder,
        t: &Targets,
        bounds: [f32; 4],
        stats: &mut Stats,
    ) {
        for (n, level) in t.levels.iter().enumerate() {
            let scale = (1u32 << (n + 1)) as f32;
            let (w, h) = (level.width(), level.height());
            let lo = |v: f32, max: u32| ((v - REACH) / scale).floor().clamp(0.0, max as f32) as u32;
            let hi = |v: f32, max: u32| ((v + REACH) / scale).ceil().clamp(0.0, max as f32) as u32;
            let (x0, y0) = (lo(bounds[0], w), lo(bounds[1], h));
            let (x1, y1) = (hi(bounds[2], w), hi(bounds[3], h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let view = level.create_view(&Default::default());
            let mut pass = pass_over(enc, &view, wgpu::LoadOp::Load);
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_pipeline(&self.down);
            pass.set_bind_group(0, &t.steps[n], &[]);
            pass.draw(0..3, 0..1);
            stats.passes += 1;
            stats.draws += 1;
        }
    }

    /// The runs `range` of `batch`, drawn in order into `pass`.
    fn draw_runs<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        runs: &[batch::Run],
        keys: &[(usize, usize, usize)],
        glass: Option<&'a wgpu::BindGroup>,
        size: (u32, u32),
        stats: &mut Stats,
    ) {
        stats.draws += runs.len() as u32;
        let mut scissor = None;
        for run in runs {
            if run.clip != scissor {
                let [x, y, w, h] = run.clip.unwrap_or([0, 0, size.0, size.1]);
                // A clip past the target is cut to it; wgpu refuses a larger one.
                let (x, y) = (x.min(size.0), y.min(size.1));
                pass.set_scissor_rect(x, y, w.min(size.0 - x), h.min(size.1 - y));
                scissor = run.clip;
            }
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
                Kind::Glass => {
                    pass.set_pipeline(&self.glass);
                    if let Some(bind) = glass {
                        pass.set_bind_group(1, bind, &[]);
                    }
                }
            }
            pass.draw(0..6, run.start..run.end);
        }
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
        let allocs = self.allocs;
        let mut stats = Stats::default();
        let batch = self.prepare(scene, text)?;
        stats.instance_bytes = batch.bytes.len() as u32;
        let keys = self.pictures(&batch)?;
        if batch.bytes.len() > self.instances.size() as usize {
            self.instances = instance_buffer(&self.device, batch.bytes.len());
            self.allocs += 1;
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
        if batch.has_glass {
            self.targets(size);
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        if batch.has_glass {
            self.render_glass(&mut enc, &batch, &keys, target, colour, &mut stats);
        } else {
            let mut pass = pass_over(&mut enc, target, wgpu::LoadOp::Clear(colour));
            stats.passes += 1;
            pass.set_bind_group(0, &self.view_bind, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            self.draw_runs(&mut pass, &batch.runs, &keys, None, size, &mut stats);
        }
        stats.allocations = self.allocs - allocs;
        self.stats = stats;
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
