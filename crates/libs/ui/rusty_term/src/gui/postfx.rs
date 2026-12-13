//! User post-process shader (C61 T7, card #1542): a WGSL fragment function the
//! GPU renderer runs over the finished frame. GPU only, WGSL only.
//!
//! The user file defines one function:
//!
//! ```wgsl
//! fn post(color: vec4<f32>, uv: vec2<f32>) -> vec4<f32> { return color; }
//! ```
//!
//! `color` is the frame at `uv` (0,0 top-left, linear in the surface's
//! format); the file may also read `fx.size` (pixels), `fx.time` (seconds
//! since the shader loaded, advanced only when the window repaints) and
//! `sample(uv)` (any other texel). Anything that fails to compile or link
//! leaves the renderer unshaded and reports why.

use std::time::Instant;

use super::render::SHADER_MAX as MAX_SOURCE;

/// Bindings, the full-screen vertex stage and the fragment entry; the user's
/// source follows it and supplies `post`.
const PRELUDE: &str = r"
struct Fx { size: vec2<f32>, time: f32, pad: f32 };
@group(0) @binding(0) var<uniform> fx: Fx;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_samp: sampler;

fn sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src_tex, src_samp, uv, 0.0);
}

struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return post(sample(in.uv), in.uv);
}
";

/// The full module source for the user's `user` code.
pub(crate) fn compose(user: &str) -> Result<String, String> {
    if user.len() > MAX_SOURCE {
        return Err(format!("shader is over {} KiB", MAX_SOURCE / 1024));
    }
    Ok(format!("{PRELUDE}\n// ---- user shader ----\n{user}\n"))
}

/// The frame rendered offscreen, and the bind group that reads it.
struct Target {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    size: (u32, u32),
}

/// A compiled user shader and the offscreen frame it reads.
pub(crate) struct PostFx {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    format: wgpu::TextureFormat,
    target: Option<Target>,
    start: Instant,
}

impl PostFx {
    /// Compile `user` for frames of `format`. Every validation failure comes
    /// back as `Err` with the compiler's message; nothing panics.
    pub(crate) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        user: &str,
    ) -> Result<Self, String> {
        let source = compose(user)?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("user shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("postfx layout"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("postfx pipeline layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("postfx"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: "vs_main",
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: "fs_main",
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        if let Some(err) = pollster::block_on(device.pop_error_scope()) {
            return Err(cause(&err.to_string()));
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("postfx uniforms"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(PostFx {
            pipeline,
            layout,
            sampler,
            uniforms,
            format,
            target: None,
            start: Instant::now(),
        })
    }

    /// The view to render the frame into, `size` pixels (reallocated on change).
    pub(crate) fn target(&mut self, device: &wgpu::Device, size: (u32, u32)) -> &wgpu::TextureView {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("postfx frame"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("postfx bind"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.target = Some(Target { view, bind, size });
        }
        &self.target.as_ref().expect("target set above").view
    }

    /// Run the shader over the frame last rendered into [`target`](Self::target)
    /// and draw the result to `out`.
    pub(crate) fn present(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out: &wgpu::TextureView,
    ) {
        let Some(target) = &self.target else {
            return;
        };
        let fx = [
            target.size.0 as f32,
            target.size.1 as f32,
            self.start.elapsed().as_secs_f32(),
            0.0,
        ];
        queue.write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&fx));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("postfx"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("postfx pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &target.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
    }
}

fn entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

/// The longest cause shown in the notice, in characters.
const CAUSE_MAX: usize = 240;

/// Lines the built-in code takes ahead of the user's first line.
fn prelude_lines() -> usize {
    PRELUDE.matches('\n').count() + 2
}

/// The cause out of wgpu's validation text, message first, then where:
/// `no definition in scope for identifier: 'nope' (line 1, col 64)`. The
/// message is what the compiler wrote under the quoted source (`│ ^^^ why`),
/// else its plain lines minus context headers. Lines are the user's own, not
/// counting the built-in code; a location inside that code says so.
fn cause(msg: &str) -> String {
    let (mut labels, mut plain, mut at) = (Vec::new(), Vec::new(), None);
    for l in msg.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(loc) = l.strip_prefix('┌') {
            at = at.or_else(|| location(loc));
        } else if let Some((_, rest)) = l.split_once('│') {
            let label = rest.trim();
            if label.starts_with(['^', '-']) {
                labels.push(label.trim_start_matches(['^', '-', ' ']).to_owned());
            }
        } else if !(l == "Validation Error"
            || l == "Caused by:"
            || l.starts_with("In ")
            || l.starts_with("Shader '")
            || l.ends_with("error:")
            || l.contains('└'))
        {
            plain.push(l.to_owned());
        }
    }
    labels.retain(|l| !l.is_empty());
    let mut text = if labels.is_empty() { plain } else { labels }.join("; ");
    if text.is_empty() {
        text = "invalid shader".to_owned();
    }
    match at {
        Some((line, col)) if line > prelude_lines() => {
            text.push_str(&format!(" (line {}, col {col})", line - prelude_lines()))
        }
        Some(_) => text.push_str(" (in the built-in code)"),
        None => {}
    }
    text.chars().take(CAUSE_MAX).collect()
}

/// `(line, col)` out of the text after `┌`, as in `─ wgsl:28:64`.
fn location(loc: &str) -> Option<(usize, usize)> {
    let mut nums = loc.rsplit(':');
    let col = nums.next()?.trim().parse().ok()?;
    let line = nums.next()?.trim().parse().ok()?;
    Some((line, col))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Option<wgpu::Device> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, _) =
            pollster::block_on(adapter.request_device(&Default::default(), None)).ok()?;
        Some(device)
    }

    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    #[test]
    fn compose_puts_the_user_code_after_the_prelude() {
        let src =
            compose("fn post(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> { return c; }").unwrap();
        assert!(src.find("fn fs_main").unwrap() < src.find("fn post").unwrap());
    }

    #[test]
    fn compose_refuses_an_oversized_source() {
        let big = " ".repeat(MAX_SOURCE + 1);
        assert!(compose(&big).unwrap_err().contains("64 KiB"));
        assert!(compose(&big[1..]).is_ok());
    }

    #[test]
    fn prelude_lines_matches_compose() {
        let src = compose("MARK").unwrap();
        let at = src.lines().position(|l| l == "MARK").unwrap();
        assert_eq!(at, prelude_lines());
    }

    #[test]
    fn cause_is_the_message_first_then_the_users_line() {
        let line = prelude_lines() + 1;
        let msg = format!(
            "Validation Error\n\nCaused by:\n  In Device::create_shader_module, label = 'user shader'\n    Shader 'user shader' parsing error:\n   ┌─ wgsl:{line}:64\n   │\n{line} │ return nope;\n   │        ^^^^ no definition in scope for identifier: 'nope'\n"
        );
        assert_eq!(
            cause(&msg),
            "no definition in scope for identifier: 'nope' (line 1, col 64)"
        );
    }

    #[test]
    fn cause_in_the_built_in_code_says_so() {
        let msg = "   ┌─ wgsl:3:1\n   │\n3  │ x\n   │ ^ bad\n";
        assert_eq!(cause(msg), "bad (in the built-in code)");
    }

    #[test]
    fn cause_is_never_empty_and_is_bounded() {
        assert_eq!(cause("Validation Error\n\nCaused by:\n"), "invalid shader");
        assert_eq!(cause(&"x".repeat(1000)).chars().count(), CAUSE_MAX);
    }

    #[test]
    fn a_valid_shader_compiles() {
        let Some(device) = device() else {
            return eprintln!("no wgpu adapter; skipping");
        };
        let ok = "fn post(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {\n\
                  return vec4<f32>(1.0 - c.rgb, c.a) * (0.5 + 0.5 * sample(uv).a + fx.size.x * 0.0 + fx.time * 0.0);\n}";
        assert!(PostFx::new(&device, FORMAT, ok).is_ok());
    }

    #[test]
    fn a_bad_shader_fails_with_a_message_not_a_panic() {
        let Some(device) = device() else {
            return eprintln!("no wgpu adapter; skipping");
        };
        for bad in [
            "",                                                                   // no `post`
            "fn post(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {",                // syntax
            "fn post(c: vec4<f32>) -> vec4<f32> { return c; }",                   // wrong signature
            "fn post(c: vec4<f32>, uv: vec2<f32>) -> f32 { return 1.0; }",        // wrong return
            "fn post(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> { return nope; }", // unknown name
        ] {
            let err = PostFx::new(&device, FORMAT, bad).err();
            assert!(err.is_some_and(|e| !e.is_empty()), "accepted: {bad}");
        }
    }
}
