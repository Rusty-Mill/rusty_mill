//! GPU renderer (wgpu): a shelf-packed RGBA glyph atlas + instanced quads,
//! in three layers sharing one render pass:
//!
//! 1. **Base cells** (opaque, `REPLACE` blending): one quad per cell (or per
//!    wide-glyph lead, spanning its cells) carrying background, cursor, and
//!    underline/strike decoration state; single-cell glyphs sample their
//!    atlas tile directly, mixed `bg`→`fg` by coverage in the shader.
//! 2. **Overlay glyphs** (alpha-blended): shaped ligature runs — the same
//!    GSUB plan the CPU renderer uses — drawn as multi-cell quads over the
//!    base layer, so a ligature can span cells with differing backgrounds.
//! 3. **Images** (alpha-blended, own pipeline + per-image textures): placed
//!    Sixel/Kitty/iTerm2 images at full pixel resolution, and Kitty Unicode
//!    placeholder cells sampling their slice of the placement grid. Animated
//!    images re-upload per frame through a bounded texture cache.
//!
//! The atlas is RGBA: ordinary glyphs upload as white×coverage (so the
//! shader's `fg × texel` tint works unchanged), color-emoji bitmap strikes
//! upload their real pixels with the instance's `fg` forced to white.
//! Tiles are shelf-packed at any multiple of the cell width, replacing the
//! old fixed 32×32 one-cell slot grid (and its 1024-glyph cap).
//! [`GpuCore`] is target-agnostic (renders to any texture view), so the
//! windowed [`GpuRenderer`] and the headless render-to-texture test share it.
//!
//! Each pane row's base and overlay instances are cached with the row's
//! [`RowState`]; a frame rebuilds only the rows whose state changed and
//! replays the rest.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use winit::window::Window;

#[cfg(test)]
use crate::core::Grid;
use crate::core::{
    ATTR_BOLD, ATTR_ITALIC, ATTR_OVERLINE, ATTR_STRIKE, ATTR_UNDERLINE, ATTR_UNDERLINE_COLOR, Cell,
    CursorShape, LineAttr, UnderlineStyle, WIDE_TRAILER, char_width,
};

use super::damage::{self, RowState};
use super::font::{FontCache, Glyph, GlyphSource, Style};
use super::paint::Pixmap;
use super::postfx::PostFx;
use super::render::{
    PaneFrame, Renderer, Scene, SearchColors, concealed, drawn, glyph_char, is_overlay_mark,
};

/// The part of atlas tile `rect` (`x, y, w, h`) a row of size `attr` shows:
/// a DECDHL half samples its half of the tile, stretched over the cell.
fn half_tile(rect: (u32, u32, u32, u32), attr: LineAttr) -> (u32, u32, u32, u32) {
    let (x, y, w, h) = rect;
    match attr {
        LineAttr::DoubleTop => (x, y, w, h / 2),
        LineAttr::DoubleBottom => (x, y + h / 2, w, h - h / 2),
        LineAttr::Single | LineAttr::DoubleWidth => rect,
    }
}

/// [`Instance::deco`] bits for strikethrough and overline.
const DECO_STRIKE: u32 = 8;
const DECO_OVERLINE: u32 = 16;

/// The decoration bits (see [`Instance::deco`]) a row of size `attr` draws:
/// a DECDHL line's underline sits on its bottom half, overline and strike on
/// its top half.
fn half_deco(deco: u32, attr: LineAttr) -> u32 {
    match attr {
        LineAttr::DoubleTop => deco & !0b111,
        LineAttr::DoubleBottom => deco & !(DECO_STRIKE | DECO_OVERLINE),
        LineAttr::Single | LineAttr::DoubleWidth => deco,
    }
}

/// Atlas texture edge (clamped to the device limit at creation).
const ATLAS_MAX: u32 = 2048;
/// Bound on cached per-image GPU textures; overflow clears the cache (the
/// next frame re-uploads what it actually draws).
const IMG_CACHE_MAX: usize = 32;

const SHADER: &str = r#"
struct Uniforms { screen: vec2<f32>, cell: vec2<f32>, atlas: vec2<f32>, origin: vec2<f32>, opacity: f32, bar_inset: f32, bar: vec2<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_smp: sampler;

struct Inst {
    @location(0) col: u32,
    @location(1) row: u32,
    @location(2) span: u32,
    @location(3) uv_xy: u32,
    @location(4) uv_wh: u32,
    @location(5) fg: u32,
    @location(6) bg: u32,
    @location(7) curs: u32,
    @location(8) ccol: u32,
    @location(9) deco: u32,
    @location(10) dcol: u32,
    @location(11) kind: u32,
    @location(12) off: u32,
};
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) fg: vec4<f32>,
    @location(2) bg: vec4<f32>,
    @location(3) @interpolate(flat) curs: u32,
    @location(4) @interpolate(flat) ccol: vec4<f32>,
    @location(5) local: vec2<f32>,
    @location(6) @interpolate(flat) deco: u32,
    @location(7) dcol: vec4<f32>,
    @location(8) @interpolate(flat) kind: u32,
};

fn unpack(c: u32) -> vec4<f32> {
    return vec4(f32((c >> 16u) & 0xffu) / 255.0,
                f32((c >> 8u) & 0xffu) / 255.0,
                f32(c & 0xffu) / 255.0, 1.0);
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Inst) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let corner = corners[vi];
    let span = f32(max(inst.span, 1u));
    // Grid content sits at the grid origin (padding plus the chrome bar
    // above it). Bar cells (chrome: deco bit 5; status ribbon: bit 6) lay
    // out on the UI font's own cell (`u.bar`), which the font zoom leaves
    // alone, and stay horizontally flush. The chrome row sits
    // bar_inset px below the top edge, so the strip band shows above the
    // tabs; the band quad itself carries deco bit 7 and stays absolute.
    // The status ribbon is anchored flush to the window's bottom edge.
    // Command gutter marks (kind 3) are a 3px stripe hugging the cell
    // column's left edge from outside (1px gap), one cell tall, padded by
    // the grid origin like any grid content.
    // A pane placed in pixels (an attached window's block) adds `off`,
    // `x << 16 | y`.
    let off = vec2(f32(inst.off >> 16u), f32(inst.off & 0xffffu));
    var px = (vec2<f32>(f32(inst.col), f32(inst.row)) + corner * vec2(span, 1.0)) * u.cell
        + u.origin + off;
    if (inst.kind == 3u) {
        px = vec2(f32(inst.col) * u.cell.x - 4.0 + corner.x * 3.0,
                  (f32(inst.row) + corner.y) * u.cell.y) + u.origin + off;
    } else if ((inst.deco & 96u) != 0u) {
        px = (vec2<f32>(f32(inst.col), 0.0) + corner * vec2(span, 1.0)) * u.bar;
        if ((inst.deco & 64u) != 0u) {
            px.y = px.y + u.screen.y - u.bar.y;
        } else if ((inst.deco & 128u) == 0u) {
            px.y = px.y + u.bar_inset;
        }
    }
    let ndc = vec2(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0);
    let uv0 = vec2(f32(inst.uv_xy >> 16u), f32(inst.uv_xy & 0xffffu));
    let uvd = vec2(f32(inst.uv_wh >> 16u), f32(inst.uv_wh & 0xffffu));
    var out: VsOut;
    out.pos = vec4(ndc, 0.0, 1.0);
    out.uv = (uv0 + corner * uvd) / u.atlas;
    out.fg = unpack(inst.fg);
    out.bg = unpack(inst.bg);
    out.curs = inst.curs;
    out.ccol = unpack(inst.ccol);
    out.local = corner;
    out.deco = inst.deco;
    out.dcol = unpack(inst.dcol);
    out.kind = inst.kind;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(atlas_tex, atlas_smp, in.uv);
    // Overlay glyphs (shaped ligature runs) alpha-blend over the base layer;
    // the pipeline's alpha blend preserves the target's alpha (= opacity).
    if (in.kind == 1u) {
        return vec4(in.fg.rgb * t.rgb, t.a);
    }
    // Solid overlay fill (cursor-trail ghosts, kind 2; command gutter
    // stripes, kind 3): fg at curs/255 alpha.
    if (in.kind == 2u || in.kind == 3u) {
        return vec4(in.fg.rgb, f32(in.curs) / 255.0);
    }
    let glyph = vec4(in.fg.rgb * t.rgb, 1.0);
    let base = mix(in.bg, glyph, t.a);
    // curs: 0 none/block (block uses the fg/bg swap); 2 underline, 3 bar.
    if (in.curs == 2u && in.local.y >= 0.85) { return vec4(in.ccol.rgb, u.opacity); }
    if (in.curs == 3u && in.local.x <= 0.12) { return vec4(in.ccol.rgb, u.opacity); }
    // deco: bit 4 (16) overline; bit 3 (8) strikethrough; bits 0-2 underline
    // style (0 = none, per UnderlineStyle::pack_into's 1-5 encoding). Drawn
    // as thin stripes near the cell's bottom (underline), vertical middle
    // (strike) or top (overline), matching the CPU rasterizer.
    if ((in.deco & 8u) != 0u && in.local.y >= 0.45 && in.local.y < 0.55) {
        return vec4(in.dcol.rgb, u.opacity);
    }
    // Overline (bit 4): a stripe along the top edge in the text colour.
    if ((in.deco & 16u) != 0u && in.local.y < 0.08) {
        return vec4(in.fg.rgb, u.opacity);
    }
    let style = in.deco & 7u;
    if (style != 0u) {
        let thick = 0.08;
        let bottom = 1.0 - thick - 0.05;
        if (style == 1u && in.local.y >= bottom && in.local.y < bottom + thick) {
            return vec4(in.dcol.rgb, u.opacity);
        }
        if (style == 2u && ((in.local.y >= bottom && in.local.y < bottom + thick)
            || (in.local.y >= bottom - 2.0 * thick && in.local.y < bottom - thick))) {
            return vec4(in.dcol.rgb, u.opacity);
        }
        if (style == 3u) {
            let amp = 0.06;
            let y = bottom + sin(in.local.x * 6.283185) * amp;
            if (in.local.y >= y - thick * 0.5 && in.local.y < y + thick * 0.5) {
                return vec4(in.dcol.rgb, u.opacity);
            }
        }
        if (style == 4u && in.local.y >= bottom && in.local.y < bottom + thick
            && fract(in.local.x * 6.0) < 0.5) {
            return vec4(in.dcol.rgb, u.opacity);
        }
        if (style == 5u && in.local.y >= bottom && in.local.y < bottom + thick
            && fract(in.local.x * 3.0) < 0.6) {
            return vec4(in.dcol.rgb, u.opacity);
        }
    }
    return vec4(base.rgb, u.opacity);
}
"#;

const IMG_SHADER: &str = r#"
struct Uniforms { screen: vec2<f32>, cell: vec2<f32>, atlas: vec2<f32>, origin: vec2<f32>, opacity: f32, bar_inset: f32, bar: vec2<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(2) var smp: sampler;
@group(1) @binding(0) var img: texture_2d<f32>;

struct Inst {
    @location(0) col: i32,
    @location(1) row: i32,
    @location(2) cols: u32,
    @location(3) rows: u32,
    @location(4) uv: vec4<f32>,
    @location(5) screen: u32,
    @location(6) off: u32,
};
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Inst) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let corner = corners[vi];
    let size = vec2(f32(inst.cols), f32(inst.rows));
    // Grid images are placed in cells from the grid origin; a screen image
    // (an attached window's top strip) in pixels from the window's corner.
    let off = vec2(f32(inst.off >> 16u), f32(inst.off & 0xffffu));
    var px = (vec2(f32(inst.col), f32(inst.row)) + corner * size) * u.cell + u.origin + off;
    if (inst.screen == 1u) {
        px = vec2(f32(inst.col), f32(inst.row)) + corner * size;
    }
    let ndc = vec2(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0);
    var out: VsOut;
    out.pos = vec4(ndc, 0.0, 1.0);
    out.uv = inst.uv.xy + corner * inst.uv.zw;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(img, smp, in.uv);
    return vec4(t.rgb, t.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    col: u32,
    row: u32,
    /// Quad width in cells (wide glyphs and ligatures span several).
    span: u32,
    /// Atlas tile origin, `x << 16 | y` in texels.
    uv_xy: u32,
    /// Atlas tile size, `w << 16 | h` in texels.
    uv_wh: u32,
    fg: u32,
    bg: u32,
    curs: u32,
    ccol: u32,
    /// Bit 4: overline. Bit 3: strikethrough. Bits 0-2: underline style, `0` none else
    /// `UnderlineStyle`'s 1-5 encoding (straight/double/curly/dotted/dashed).
    deco: u32,
    /// Underline/strike stripe color (`dcol`), used only when `deco != 0`.
    dcol: u32,
    /// 0 = base cell (opaque), 1 = overlay glyph (alpha-blended).
    kind: u32,
    /// Pixels added to a grid instance's place, `x << 16 | y`: an attached
    /// window's block sits in pixels (see `PaneFrame::px`).
    off: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ImgInstance {
    /// Cell position; signed — a scrolled image's top row can be negative.
    col: i32,
    row: i32,
    cols: u32,
    rows: u32,
    /// Normalized source rect `(x, y, w, h)` within the image texture.
    uv: [f32; 4],
    /// `1`: `col`, `row`, `cols` and `rows` are pixels from the window's
    /// top-left corner, not cells from the grid origin.
    screen: u32,
    /// As [`Instance::off`], for a grid image.
    off: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    screen: [f32; 2],
    cell: [f32; 2],
    atlas: [f32; 2],
    /// Pixel offset of grid content: the `[window] padding` band, plus the
    /// chrome bar above it (see `render::grid_top`). The vertex shaders add
    /// it to everything except the bars.
    origin: [f32; 2],
    /// Window background opacity (`[window] opacity` config key), `0.0`-`1.0`.
    /// Written as every base fragment's alpha; only visible when the surface
    /// was configured for straight-alpha compositing (see
    /// `GpuCore::alpha_mode`).
    opacity: f32,
    /// Pixels the chrome row is pushed down from the window's top edge, so a
    /// strip-colored band (drawn separately, exempt via deco bit 7) shows
    /// above the tabs. See `render::bar_inset`.
    bar_inset: f32,
    /// The bars' cell size: the UI font's, independent of the grid's zoom.
    bar: [f32; 2],
}

/// A glyph's identity in the atlas: plain chars by `(char, style)`, shaped
/// (GSUB) glyphs by their cached `Rc` pointer — stable for the `FontCache`'s
/// lifetime, and the renderer is rebuilt whenever the font is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TileKey {
    Char(char, Style),
    /// A chrome/status bar char, drawn in the UI font at its own cell size.
    Bar(char, Style),
    Shaped(usize),
    /// A combining mark centered over a base `span` cells wide.
    Mark(char, Style, usize),
    /// A glyph stored wider than its scalar (a mode 2027 VS16 cluster on a
    /// narrow base), drawn at its own size in a `span`-cell tile.
    Spanned(char, Style, usize),
}

/// One pane row's instances as last built, and what they were built from.
struct CachedRow {
    state: RowState,
    /// [`GpuCore::atlas_epoch`] when built: a recycled atlas moves tiles.
    epoch: u64,
    base: Vec<Instance>,
    overlay: Vec<Instance>,
}

/// The inputs every row of a pane shares; any change rebuilds them all.
#[derive(PartialEq)]
struct RowContext {
    origin: (usize, usize),
    font: u64,
    cursor_color: u32,
    min_contrast: u32,
    search: SearchColors,
    status: Option<Vec<Cell>>,
}

/// One pane's cached rows.
#[derive(Default)]
struct PaneRows {
    context: Option<RowContext>,
    rows: Vec<Option<CachedRow>>,
}

/// Target-agnostic GPU compositor: device, pipelines, and glyph atlas.
pub(crate) struct GpuCore {
    /// The adapter is a software rasteriser: the CPU still draws.
    software: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    base_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    img_pipeline: wgpu::RenderPipeline,
    atlas: wgpu::Texture,
    atlas_w: u32,
    atlas_h: u32,
    /// Shelf packer state: the current shelf's fill x, top y and height.
    /// A shelf is as tall as its tallest tile (grid or bar cells).
    shelf_x: u32,
    shelf_y: u32,
    shelf_h: u32,
    tiles: HashMap<TileKey, (u32, u32, u32, u32)>,
    /// Bumped each time the atlas is recycled.
    atlas_epoch: u64,
    /// Per pane, in paint order.
    row_cache: Vec<PaneRows>,
    /// The last frame's lists, cleared and refilled by the next one so a
    /// steady frame allocates no new `Vec`s.
    spare: FrameLists,
    base_buf: InstanceBuffer,
    overlay_buf: InstanceBuffer,
    img_buf: InstanceBuffer,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    img_bind_layout: wgpu::BindGroupLayout,
    /// Per-image textures for the image pipeline, keyed by content identity
    /// (`(kind, id, revision)`), bounded by [`IMG_CACHE_MAX`].
    img_cache: HashMap<(u8, u64, u64), Rc<wgpu::BindGroup>>,
    cell_w: u32,
    cell_h: u32,
    /// The color format render targets must use.
    pub(crate) format: wgpu::TextureFormat,
    /// The composite-alpha mode negotiated at surface creation:
    /// `PostMultiplied` (straight, unmultiplied alpha — what the fragment
    /// shader produces) when the surface/platform offers it, else `Opaque`.
    /// Deliberately never `PreMultiplied`: the shader doesn't premultiply,
    /// so picking that mode would composite wrong (a bright halo) rather
    /// than just not being transparent — `Opaque` degrades gracefully
    /// instead. `None` for the headless (no real surface) test path.
    pub(crate) alpha_mode: Option<wgpu::CompositeAlphaMode>,
    /// Window background opacity in effect (`[window] opacity`), `0.0`-`1.0`.
    opacity: f32,
}

impl GpuCore {
    /// Build the device, pipelines, and atlas. `compatible_surface` (when
    /// windowed) constrains adapter selection and the chosen format. `None`
    /// on no adapter.
    pub(crate) fn new(
        instance: &wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'static>>,
        font: &mut FontCache,
    ) -> Option<GpuCore> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface,
            force_fallback_adapter: false,
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("rusty_term"),
                required_features: wgpu::Features::empty(),
                // Use the adapter's real capabilities, not `downlevel_defaults()`
                // (whose `max_texture_dimension_2d` is 2048) — a native window is
                // routinely wider than 2048px, and the surface is a texture, so a
                // low cap makes `Surface::configure` reject normal window sizes.
                required_limits: adapter.limits(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        ))
        .ok()?;

        let (format, alpha_mode) = match compatible_surface {
            Some(surface) => {
                let caps = surface.get_capabilities(&adapter);
                let format = caps
                    .formats
                    .iter()
                    .copied()
                    .find(|f| !f.is_srgb())
                    .unwrap_or(caps.formats[0]);
                let alpha_mode = caps
                    .alpha_modes
                    .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
                    .then_some(wgpu::CompositeAlphaMode::PostMultiplied);
                (format, alpha_mode)
            }
            None => (wgpu::TextureFormat::Rgba8Unorm, None),
        };

        let (cell_w, cell_h) = font.cell_size();
        let (cell_w, cell_h) = (cell_w.max(1) as u32, cell_h.max(1) as u32);
        let max_dim = device.limits().max_texture_dimension_2d;
        let atlas_w = ATLAS_MAX.min(max_dim);
        let atlas_h = ATLAS_MAX.min(max_dim);
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: atlas_w,
                height: atlas_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bind layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bind group"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let img_bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image bind layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cells"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let img_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("images"),
            source: wgpu::ShaderSource::Wgsl(IMG_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline layout"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let img_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("image pipeline layout"),
            bind_group_layouts: &[&bind_layout, &img_bind_layout],
            push_constant_ranges: &[],
        });
        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Uint32, 1 => Uint32, 2 => Uint32, 3 => Uint32, 4 => Uint32, 5 => Uint32, 6 => Uint32, 7 => Uint32, 8 => Uint32, 9 => Uint32, 10 => Uint32, 11 => Uint32, 12 => Uint32],
        };
        // Straight-alpha "over" for glyph overlays and images; the target's
        // alpha channel (the window opacity) is preserved, not blended away.
        let over = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_cells_pipeline = |label: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: "vs",
                    buffers: std::slice::from_ref(&instance_layout),
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: "fs",
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let base_pipeline = make_cells_pipeline("base cells", Some(wgpu::BlendState::REPLACE));
        let overlay_pipeline = make_cells_pipeline("overlay glyphs", Some(over));
        let img_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ImgInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Sint32, 1 => Sint32, 2 => Uint32, 3 => Uint32, 4 => Float32x4, 5 => Uint32, 6 => Uint32],
        };
        let img_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("images pipeline"),
            layout: Some(&img_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &img_shader,
                entry_point: "vs",
                buffers: &[img_instance_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &img_shader,
                entry_point: "fs",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(over),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let mut core = GpuCore {
            software: adapter.get_info().device_type == wgpu::DeviceType::Cpu,
            device,
            queue,
            base_pipeline,
            overlay_pipeline,
            img_pipeline,
            atlas,
            atlas_w,
            atlas_h,
            shelf_x: 0,
            shelf_y: 0,
            shelf_h: 0,
            tiles: HashMap::new(),
            atlas_epoch: 0,
            row_cache: Vec::new(),
            spare: FrameLists::default(),
            base_buf: InstanceBuffer::new("base instances"),
            overlay_buf: InstanceBuffer::new("overlay instances"),
            img_buf: InstanceBuffer::new("image instances"),
            uniform_buf,
            bind_group,
            img_bind_layout,
            img_cache: HashMap::new(),
            cell_w,
            cell_h,
            format,
            alpha_mode,
            opacity: 1.0,
        };
        // Reserve the first tile for blank (space / overflow fallback).
        core.tile_for_char(' ', Style::Regular, font);
        Some(core)
    }

    /// Shelf-allocate a `w × h` texel rect, or `None` when the atlas is
    /// full (the caller recycles the atlas and retries). A tile that does
    /// not fit the current shelf's width or height starts a new shelf.
    fn alloc_shelf(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let w = w.min(self.atlas_w);
        if self.shelf_x > 0 && (self.shelf_x + w > self.atlas_w || h > self.shelf_h) {
            self.shelf_x = 0;
            self.shelf_y += self.shelf_h;
            self.shelf_h = 0;
        }
        if self.shelf_y + h > self.atlas_h {
            return None;
        }
        self.shelf_h = self.shelf_h.max(h);
        let at = (self.shelf_x, self.shelf_y);
        self.shelf_x += w;
        Some(at)
    }

    /// Upload `glyph` as an RGBA tile spanning `span` grid cells and return
    /// its atlas rect (see [`Self::upload_rect`]).
    fn upload_tile(
        &mut self,
        key: TileKey,
        glyph: &Glyph,
        span: usize,
        baseline: i32,
    ) -> (u32, u32, u32, u32) {
        let w = (span.max(1) as u32) * self.cell_w;
        self.upload_rect(key, glyph, (w, self.cell_h), baseline)
    }

    /// Upload `glyph` as an RGBA tile of `(w, h)` texels and return its
    /// atlas rect. Ordinary coverage glyphs upload white×alpha (the shader
    /// tints by `fg`); color glyphs (emoji strikes) upload their own pixels.
    fn upload_rect(
        &mut self,
        key: TileKey,
        glyph: &Glyph,
        (w, h): (u32, u32),
        baseline: i32,
    ) -> (u32, u32, u32, u32) {
        if let Some(&r) = self.tiles.get(&key) {
            return r;
        }
        let w = w.max(1);
        let h = h.max(1);
        let (x, y) = match self.alloc_shelf(w, h) {
            Some(at) => at,
            None => {
                // Atlas full: recycle it (drop every cached tile and restart the
                // shelf cursor) rather than rendering blanks forever. In-flight
                // frames still sample the old texels; the visual glitch lasts one
                // frame, versus permanently blank glyphs.
                self.tiles.clear();
                self.atlas_epoch += 1;
                self.shelf_x = 0;
                self.shelf_y = 0;
                self.shelf_h = 0;
                match self.alloc_shelf(w, h) {
                    Some(at) => at,
                    // Wider than the atlas itself: draw as background.
                    None => return (0, 0, 0, 0),
                }
            }
        };
        let mut tile = vec![0u8; (w * h) as usize * 4];
        for gy in 0..glyph.height {
            let ty = baseline + glyph.top + gy as i32;
            if ty < 0 || ty as u32 >= h {
                continue;
            }
            for gx in 0..glyph.width {
                let tx = glyph.left + gx as i32;
                if tx < 0 || tx as u32 >= w {
                    continue;
                }
                let o = ((ty as u32 * w) + tx as u32) as usize * 4;
                match &glyph.color {
                    Some(color) => {
                        let argb = color[gy * glyph.width + gx];
                        tile[o] = ((argb >> 16) & 0xFF) as u8;
                        tile[o + 1] = ((argb >> 8) & 0xFF) as u8;
                        tile[o + 2] = (argb & 0xFF) as u8;
                        tile[o + 3] = ((argb >> 24) & 0xFF) as u8;
                    }
                    None => {
                        let a = glyph.coverage[gy * glyph.width + gx];
                        tile[o] = 255;
                        tile[o + 1] = 255;
                        tile[o + 2] = 255;
                        tile[o + 3] = a;
                    }
                }
            }
        }
        self.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.atlas,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &tile,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let rect = (x, y, w, h);
        self.tiles.insert(key, rect);
        rect
    }

    /// The atlas rect for a plain character (wide chars get a two-cell tile,
    /// so CJK/emoji are no longer clipped to their lead cell).
    fn tile_for_char(
        &mut self,
        ch: char,
        style: Style,
        font: &mut FontCache,
    ) -> ((u32, u32, u32, u32), bool) {
        let span = char_width(ch).max(1);
        let baseline = font.baseline();
        let glyph = font.glyph(ch, style);
        let color = glyph.color.is_some();
        (
            self.upload_tile(TileKey::Char(ch, style), &glyph, span, baseline),
            color,
        )
    }

    /// The atlas rect for a bar (chrome/status) character, drawn in the UI
    /// font `ui` at its own cell size; keyed apart from grid glyphs.
    fn tile_for_bar_char(
        &mut self,
        ch: char,
        style: Style,
        ui: &mut FontCache,
    ) -> ((u32, u32, u32, u32), bool) {
        let (cw, ch_px) = ui.cell_size();
        let span = char_width(ch).max(1) as u32;
        let baseline = ui.baseline();
        let glyph = ui.glyph(ch, style);
        let size = (span * cw.max(1) as u32, ch_px.max(1) as u32);
        (
            self.upload_rect(TileKey::Bar(ch, style), &glyph, size, baseline),
            glyph.color.is_some(),
        )
    }

    /// The tile of combining mark `ch`, its ink centered over a base glyph
    /// `span` cells wide (#1160).
    fn tile_for_mark(
        &mut self,
        ch: char,
        style: Style,
        span: usize,
        font: &mut FontCache,
    ) -> (u32, u32, u32, u32) {
        let key = TileKey::Mark(ch, style, span);
        if let Some(&r) = self.tiles.get(&key) {
            return r;
        }
        let glyph = font.glyph(ch, style);
        let centered = Glyph {
            left: (span as i32 * self.cell_w as i32 - glyph.width as i32) / 2,
            coverage: glyph.coverage.clone(),
            color: glyph.color.clone(),
            ..*glyph
        };
        self.upload_tile(key, &centered, span, font.baseline())
    }

    /// Set the window background opacity (`[window] opacity`), clamped to
    /// `0.0..=1.0`. A no-op visually unless `alpha_mode` negotiated straight
    /// alpha compositing — see [`Self::alpha_mode`].
    pub(crate) fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// `bar` is the UI font's cell size, which lays out both bars.
    fn write_uniforms(
        &self,
        width: u32,
        height: u32,
        pad: usize,
        chrome: &[Cell],
        scene: Scene,
        bar: (usize, usize),
    ) {
        // With a chrome bar, the bar sits `bar_inset` px below the top edge
        // and the grid starts below it, preserving the pad-sized gap between
        // them (the bottom pad absorbs it).
        let inset = if chrome.is_empty() {
            0
        } else {
            super::render::bar_inset(pad, bar.1)
        };
        let top = super::render::grid_top(chrome, scene.strip, pad, bar.1);
        let uniforms = Uniforms {
            screen: [width.max(1) as f32, height.max(1) as f32],
            cell: [self.cell_w as f32, self.cell_h as f32],
            atlas: [self.atlas_w as f32, self.atlas_h as f32],
            origin: [pad as f32, top as f32],
            opacity: self.opacity,
            bar_inset: inset as f32,
            bar: [bar.0 as f32, bar.1 as f32],
        };
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));
    }

    /// A base (opaque) instance sampling `rect`.
    #[allow(clippy::too_many_arguments)]
    fn base_inst(
        col: u32,
        row: u32,
        span: u32,
        rect: (u32, u32, u32, u32),
        fg: u32,
        bg: u32,
        curs: u32,
        ccol: u32,
        deco: u32,
        dcol: u32,
    ) -> Instance {
        Instance {
            col,
            row,
            span,
            uv_xy: (rect.0 << 16) | (rect.1 & 0xFFFF),
            uv_wh: (rect.2 << 16) | (rect.3 & 0xFFFF),
            fg,
            bg,
            curs,
            ccol,
            deco,
            dcol,
            kind: 0,
            off: 0,
        }
    }

    /// Render `grid` into `view` (a surface frame or an offscreen texture).
    /// A non-empty `chrome` row is drawn in the same font as the grid, which
    /// starts one row down (see [`Renderer::render`]).
    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub(crate) fn render(
        &mut self,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
        grid: &Grid,
        chrome: &[Cell],
        font: &mut FontCache,
        cursor_on: bool,
    ) {
        self.write_uniforms(width, height, 0, chrome, Scene::default(), font.cell_size());
        let mut frame = FrameLists::default();
        self.append_chrome(&mut frame, chrome, font);
        let view_grid = grid.frame_view();
        let pane = PaneFrame {
            grid: &view_grid,
            col0: 0,
            row0: 0,
            px: (0, 0),
            focused: true,
            cursor_on,
            trail: Vec::new(),
            hover_link: None,
            marks: Vec::new(),
            search: SearchColors::default(),
        };
        self.append_grid(&mut frame, &pane, &mut PaneRows::default(), font);
        self.draw_frame(view, &frame, Some(0x000000));
    }

    /// Append the chrome bar's cells, drawn in the UI font `ui`. Every
    /// instance carries deco bit 5, which the vertex shader lays out on the
    /// bar cell at the window's top (see the `SHADER` source).
    fn append_chrome(&mut self, frame: &mut FrameLists, chrome: &[Cell], ui: &mut FontCache) {
        self.append_bar(frame, chrome, ui, 32);
    }

    /// Append the bottom status ribbon's cells: like [`Self::append_chrome`]
    /// but every instance carries deco bit 6, which the vertex shader anchors
    /// flush to the window's bottom edge (see the `SHADER` source).
    fn append_status(&mut self, frame: &mut FrameLists, status: &[Cell], ui: &mut FontCache) {
        self.append_bar(frame, status, ui, 64);
    }

    /// Append one bar's cells in the UI font, each tagged with `bit`.
    fn append_bar(&mut self, frame: &mut FrameLists, cells: &[Cell], ui: &mut FontCache, bit: u32) {
        for (col, cell) in cells.iter().enumerate() {
            if cell.flags & WIDE_TRAILER != 0 {
                continue;
            }
            let style = Style::new(cell.flags & ATTR_BOLD != 0, cell.flags & ATTR_ITALIC != 0);
            let (rect, color) = self.tile_for_bar_char(cell.ch, style, ui);
            let fg = if color { 0xFFFFFF } else { cell.fg };
            // Chrome cells carry underline state for the active tab's accent
            // line; `plain` — no cursor/selection swap happens up here.
            let (deco, dcol) = deco_for(cell.flags, cell.underline_color, fg, true, false);
            frame.base.push(Self::base_inst(
                col as u32,
                0,
                char_width(cell.ch).max(1) as u32,
                rect,
                fg,
                cell.bg,
                0,
                0,
                deco | bit,
                dcol,
            ));
        }
    }

    /// Append pane `p`'s cell, ligature-run, image, and IME-preedit draws at
    /// its cell offset. The cursor and preedit show only when focused;
    /// selection and search highlights come from the grid's state. Rows
    /// whose state matches `cache` replay their cached instances.
    fn append_grid(
        &mut self,
        frame: &mut FrameLists,
        p: &PaneFrame,
        cache: &mut PaneRows,
        font: &mut FontCache,
    ) {
        let (grid, col0, row0) = (p.grid, p.col0, p.row0);
        let (focused, cursor_on, hover_link) = (p.focused, p.cursor_on, p.hover_link);
        let context = RowContext {
            origin: (col0, row0),
            font: font.id(),
            cursor_color: grid.cursor_color,
            min_contrast: grid.min_contrast.to_bits(),
            search: p.search,
            status: grid.status_row().map(<[Cell]>::to_vec),
        };
        if cache.context.as_ref() != Some(&context) {
            cache.rows.clear();
            cache.context = Some(context);
        }
        cache.rows.resize_with(grid.rows, || None);
        let cursor = (focused && grid.cursor_visible && grid.view_offset == 0 && cursor_on)
            .then_some(grid.cursor);
        let status = grid.status_row();
        let last_row = grid.rows.saturating_sub(1);
        let blank = *self
            .tiles
            .get(&TileKey::Char(' ', Style::Regular))
            .unwrap_or(&(0, 0, 0, 0));

        // One resolved record per column of the current row, for run planning.
        struct Resolved {
            cell: Cell,
            fg: u32,
            bg: u32,
            curs: u32,
            ccol: u32,
            deco: u32,
            dcol: u32,
            /// Eligible to join a shaped (GSUB) run.
            run_ok: bool,
            /// Skip entirely (wide trailer).
            trailer: bool,
        }

        for row in 0..grid.rows {
            let state = damage::row_state(p, row);
            if let Some(c) = &cache.rows[row]
                && c.epoch == self.atlas_epoch
                && state.same(&c.state)
            {
                frame.base.extend_from_slice(&c.base);
                frame.overlay.extend_from_slice(&c.overlay);
                continue;
            }
            let (epoch, base0, overlay0) =
                (self.atlas_epoch, frame.base.len(), frame.overlay.len());
            let on_status = status.is_some() && row == last_row;
            // Bidi (implicit mode): the row's visual/logical permutation, or
            // `None` (identity) for pure-LTR/status rows — mirrors the CPU
            // renderer. Cell state stays logical; only the emitted instance
            // X position (and glyph mirroring) go through the map.
            let bidi = grid.bidi_row(row);
            let vis = |col: usize| -> usize {
                bidi.as_ref()
                    .and_then(|b| b.log2vis.get(col))
                    .map_or(col, |&v| v as usize)
            };
            // DECDWL/DECDHL: each cell's quad spans twice the columns (the
            // tile stretches), DECDHL halves sample half the tile each.
            let attr = grid.line_attr(row);
            let scale = if attr == LineAttr::Single { 1 } else { 2 };
            let mut cols: Vec<Resolved> = Vec::with_capacity(grid.cols);
            for col in 0..grid.cols {
                let cell = drawn(if on_status {
                    status.unwrap()[col]
                } else {
                    grid.cell(col, row)
                });
                if cell.flags & WIDE_TRAILER != 0 {
                    cols.push(Resolved {
                        cell,
                        fg: 0,
                        bg: 0,
                        curs: 0,
                        ccol: 0,
                        deco: 0,
                        dcol: 0,
                        run_ok: false,
                        trailer: true,
                    });
                    continue;
                }
                let (fg, bg, curs, ccol, plain) = if !on_status && cursor == Some((col, row)) {
                    let (fg, bg, curs, ccol) = match grid.cursor_shape {
                        CursorShape::Block => (cell.bg, grid.cursor_color, 0u32, 0u32),
                        CursorShape::Underline => (cell.fg, cell.bg, 2u32, grid.cursor_color),
                        CursorShape::Bar => (cell.fg, cell.bg, 3u32, grid.cursor_color),
                    };
                    (fg, bg, curs, ccol, false)
                } else if !on_status && let Some(cur) = grid.search_highlight(col, row) {
                    let (bg, fg) = p.search.pair(cur);
                    (fg, bg, 0, 0, false)
                } else if !on_status && grid.is_selected(col, row) {
                    (cell.bg, cell.fg, 0, 0, false)
                } else {
                    (cell.fg, cell.bg, 0, 0, true)
                };
                // Minimum-contrast enforcement (`minimum_contrast` config),
                // mirroring the CPU renderer's glyph pass.
                let fg = crate::core::ensure_contrast(fg, bg, grid.min_contrast);
                let hovered = !on_status
                    && hover_link.is_some_and(|(hr, s, e)| row == hr && col >= s && col <= e);
                let (deco, dcol) = deco_for(cell.flags, cell.underline_color, fg, plain, hovered);
                // An SGR 58 colour is not `fg`: hold it to the ratio too.
                let dcol = if dcol == fg {
                    dcol
                } else {
                    crate::core::ensure_contrast(dcol, bg, grid.min_contrast)
                };
                // Same run eligibility as the CPU renderer's ligature plan.
                let run_ok = plain
                    && !concealed(&cell)
                    && cell.cluster == 0
                    && cell.ch != ' '
                    && char_width(cell.ch) == 1
                    && !super::boxdraw::is_synthesized(cell.ch)
                    && cell.ch != '\u{10EEEE}'
                    // A reordered (bidi) row draws cell-by-cell; a shaped run
                    // across visually non-adjacent cells would garble it. So
                    // does a scaled (double-width) row.
                    && bidi.is_none()
                    && attr == LineAttr::Single
                    && font.has_ligatures();
                cols.push(Resolved {
                    cell,
                    fg,
                    bg,
                    curs,
                    ccol,
                    deco,
                    dcol,
                    run_ok,
                    trailer: false,
                });
            }

            // Emit: shaped runs get blank-tile base cells + overlay glyph
            // quads; everything else keeps the single-instance direct path.
            let mut col = 0;
            while col < grid.cols {
                let r = &cols[col];
                if r.trailer {
                    col += 1;
                    continue;
                }
                if !r.run_ok {
                    let style = Style::new(
                        r.cell.flags & ATTR_BOLD != 0,
                        r.cell.flags & ATTR_ITALIC != 0,
                    );
                    // The span follows the stored character, so a concealed
                    // wide glyph still paints both columns' background.
                    let ch = glyph_char(&r.cell, bidi, col);
                    // The columns as stored, trailer included: a mode 2027
                    // VS16 cluster on a narrow base is two wide.
                    let span = if cols.get(col + 1).is_some_and(|c| c.trailer) {
                        2
                    } else {
                        1
                    };
                    let x = scale * vis(col);
                    if x >= grid.cols {
                        col += span; // past the half a double-width row shows
                        continue;
                    }
                    let quad = (scale * span).min(grid.cols - x) as u32;
                    let (rect, is_color) = if span > char_width(ch).max(1) && ch != ' ' {
                        // A two-column cluster on a narrow base: a two-cell
                        // tile, so the quad does not stretch the glyph.
                        let key = TileKey::Spanned(ch, style, span);
                        let glyph = font.glyph(ch, style);
                        let color = glyph.color.is_some();
                        (self.upload_tile(key, &glyph, span, font.baseline()), color)
                    } else {
                        self.tile_for_char(ch, style, font)
                    };
                    let fg = if is_color { 0xFFFFFF } else { r.fg };
                    frame.base.push(Self::base_inst(
                        (col0 + x) as u32,
                        (row0 + row) as u32,
                        quad,
                        half_tile(rect, attr),
                        fg,
                        r.bg,
                        r.curs,
                        r.ccol,
                        half_deco(r.deco, attr),
                        r.dcol,
                    ));
                    // A concealed cell hides its marks too; a Kitty
                    // placeholder's suffix is image metadata, never drawn.
                    let hidden = concealed(&r.cell) || r.cell.ch == '\u{10EEEE}';
                    let marks = grid
                        .cluster_suffix(&r.cell)
                        .chars()
                        .filter(|&c| !hidden && is_overlay_mark(c));
                    for mark in marks {
                        let rect = self.tile_for_mark(mark, style, span, font);
                        let mut inst = Self::base_inst(
                            (col0 + x) as u32,
                            (row0 + row) as u32,
                            quad,
                            half_tile(rect, attr),
                            r.fg,
                            0,
                            0,
                            0,
                            0,
                            0,
                        );
                        inst.kind = 1;
                        frame.overlay.push(inst);
                    }
                    col += span;
                    continue;
                }
                // A run: same style and fg, contiguous eligible cells.
                let style = Style::new(
                    r.cell.flags & ATTR_BOLD != 0,
                    r.cell.flags & ATTR_ITALIC != 0,
                );
                let fg = r.fg;
                let start = col;
                let mut run: Vec<char> = Vec::new();
                while col < grid.cols {
                    let c = &cols[col];
                    let cstyle = Style::new(
                        c.cell.flags & ATTR_BOLD != 0,
                        c.cell.flags & ATTR_ITALIC != 0,
                    );
                    if !c.run_ok || cstyle != style || c.fg != fg {
                        break;
                    }
                    run.push(c.cell.ch);
                    col += 1;
                }
                // Base cells (background + decorations) under the run.
                for (i, c) in cols[start..col].iter().enumerate() {
                    frame.base.push(Self::base_inst(
                        (col0 + start + i) as u32,
                        (row0 + row) as u32,
                        1,
                        blank,
                        c.fg,
                        c.bg,
                        c.curs,
                        c.ccol,
                        c.deco,
                        c.dcol,
                    ));
                }
                // Shaped glyph overlays.
                let baseline = font.baseline();
                let mut pos = start;
                for (glyph, span) in font.shape(&run, style) {
                    if glyph.width != 0 {
                        let key = TileKey::Shaped(Rc::as_ptr(&glyph) as usize);
                        let rect = self.upload_tile(key, &glyph, span, baseline);
                        let fg = if glyph.color.is_some() { 0xFFFFFF } else { fg };
                        let mut inst = Self::base_inst(
                            (col0 + pos) as u32,
                            (row0 + row) as u32,
                            span as u32,
                            rect,
                            fg,
                            0,
                            0,
                            0,
                            0,
                            0,
                        );
                        inst.kind = 1;
                        frame.overlay.push(inst);
                    }
                    pos += span;
                }
            }
            cache.rows[row] = Some(CachedRow {
                state,
                epoch,
                base: frame.base[base0..].to_vec(),
                overlay: frame.overlay[overlay0..].to_vec(),
            });
        }

        // Scrollbar overlay: cell-resolution thumb in the rightmost column.
        if let Some((first, len, color)) = grid.scrollbar() {
            for r in first..(first + len).min(grid.rows) {
                frame.base.push(Self::base_inst(
                    (col0 + grid.cols.saturating_sub(1)) as u32,
                    (row0 + r) as u32,
                    1,
                    blank,
                    color,
                    color,
                    0,
                    0,
                    0,
                    0,
                ));
            }
        }

        // Placed pixel images (Sixel/Kitty/iTerm2), full resolution — GPU
        // parity for the CPU renderer's overlay compositor.
        for im in grid.images() {
            if im.pw == 0 || im.ph == 0 || im.cols == 0 || im.rows == 0 {
                continue;
            }
            // An animated image (inline GIF) arrives as its current frame,
            // keyed by frame index so each frame gets its own cached texture.
            let key = match im.anim {
                Some((id, cur)) => (3u8, id as u64, cur as u64),
                None => (1u8, im.serial as u64, ((im.pw as u64) << 32) | im.ph as u64),
            };
            if let Some(bind) = self.image_texture(key, im.pw, im.ph, &im.pixels, u8::MAX) {
                frame.images.push((
                    bind,
                    ImgInstance {
                        col: (col0 + im.col) as i32,
                        row: row0 as i32 + im.top as i32,
                        cols: im.cols as u32,
                        rows: im.rows as u32,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        screen: 0,
                        off: 0,
                    },
                ));
            }
        }

        // Kitty Unicode placeholders: each cell samples its slice of the
        // placement grid from the image's current animation frame.
        if let Some(ph) = grid.placeholder_map() {
            for (i, entry) in ph.iter().enumerate() {
                let Some((id, prow, pcol)) = *entry else {
                    continue;
                };
                let Some((iw, ih, pixels)) = grid.kitty_frame(id) else {
                    continue;
                };
                let Some((pcols, prows)) =
                    grid.placeholder_grid(id, self.cell_w as usize, self.cell_h as usize)
                else {
                    continue;
                };
                let (prow, pcol) = (prow as usize, pcol as usize);
                if prow >= prows || pcol >= pcols {
                    continue;
                }
                let frame_idx = grid.kitty_current(id).unwrap_or(0) as u64;
                let key = (2u8, id as u64, frame_idx);
                let pixels = pixels.to_vec();
                if let Some(bind) = self.image_texture(key, iw, ih, &pixels, u8::MAX) {
                    let (col, row) = (i % grid.cols, i / grid.cols);
                    frame.images.push((
                        bind,
                        ImgInstance {
                            col: (col0 + col) as i32,
                            row: (row0 + row) as i32,
                            cols: 1,
                            rows: 1,
                            uv: [
                                pcol as f32 / pcols as f32,
                                prow as f32 / prows as f32,
                                1.0 / pcols as f32,
                                1.0 / prows as f32,
                            ],
                            screen: 0,
                            off: 0,
                        },
                    ));
                }
            }
        }

        if focused && !grid.ime_preedit.is_empty() && grid.view_offset == 0 {
            let crow = grid.cursor.1;
            let mut col = grid.cursor.0;
            for pch in grid.ime_preedit.chars() {
                let w = char_width(pch).max(1);
                if col + w > grid.cols {
                    break;
                }
                let base = grid.cell(col, crow);
                let (rect, is_color) = self.tile_for_char(pch, Style::Regular, font);
                let fg = if is_color { 0xFFFFFF } else { base.bg };
                frame.base.push(Self::base_inst(
                    (col0 + col) as u32,
                    (row0 + crow) as u32,
                    w as u32,
                    rect,
                    fg,
                    base.fg,
                    0,
                    0,
                    0,
                    0,
                ));
                col += w;
            }
        }
    }

    /// The cached (or freshly uploaded) texture bind group for image content
    /// `key`; `None` if the pixel buffer is inconsistent.
    fn image_texture(
        &mut self,
        key: (u8, u64, u64),
        w: usize,
        h: usize,
        pixels: &[Option<u32>],
        opacity: u8,
    ) -> Option<Rc<wgpu::BindGroup>> {
        if pixels.len() < w * h {
            return None;
        }
        if let Some(b) = self.img_cache.get(&key) {
            return Some(Rc::clone(b));
        }
        if self.img_cache.len() >= IMG_CACHE_MAX {
            self.img_cache.clear();
        }
        let mut rgba = vec![0u8; w * h * 4];
        for (i, px) in pixels[..w * h].iter().enumerate() {
            if let Some(c) = px {
                rgba[i * 4] = ((c >> 16) & 0xFF) as u8;
                rgba[i * 4 + 1] = ((c >> 8) & 0xFF) as u8;
                rgba[i * 4 + 2] = (c & 0xFF) as u8;
                rgba[i * 4 + 3] = opacity;
            }
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size: wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(w as u32 * 4),
                rows_per_image: Some(h as u32),
            },
            wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = Rc::new(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("image bind"),
            layout: &self.img_bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        }));
        self.img_cache.insert(key, Rc::clone(&bind));
        Some(bind)
    }

    /// Render a tab's `panes` into `view`, filling the gaps with `divider`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_panes(
        &mut self,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
        panes: &[super::render::PaneFrame],
        chrome: &[Cell],
        scene: Scene,
        status: &[Cell],
        font: &mut FontCache,
        ui: &mut FontCache,
        divider: u32,
        bg: u32,
        bar_bg: u32,
        pad: usize,
    ) {
        self.write_uniforms(width, height, pad, chrome, scene, ui.cell_size());
        let mut frame = std::mem::take(&mut self.spare);
        frame.clear();
        // The body goes first, as the frame's first image, drawn under
        // everything else.
        let top = super::render::grid_top(chrome, scene.strip, pad, ui.cell_size().1) - pad;
        if let Some(body) = scene.body {
            frame.backdrop = self.append_pixmap(&mut frame, body, (0, top));
        }
        self.append_panes(&mut frame, panes, font, divider, scene.body.is_none());
        self.append_bars(&mut frame, width, chrome, status, ui, bar_bg);
        if let Some(strip) = scene.strip.filter(|_| chrome.is_empty()) {
            self.append_pixmap(&mut frame, strip, (0, 0));
        }
        // Images after the panes' draw over their text.
        for (pixmap, (x, y)) in scene.over {
            self.append_pixmap(&mut frame, pixmap, (*x, top + y));
        }
        if scene.floats.is_empty() {
            // Nothing is over the tiles: what goes over them draws with them.
            self.append_top(&mut frame, scene, top);
            self.draw_frame(view, &frame, Some(bg));
            self.spare = frame;
            return;
        }
        self.draw_frame(view, &frame, Some(bg));
        // Each float is drawn over what is there: its frame, which hides the
        // tiles and floats under it, then its pane and veil. Images draw after
        // the cells of a pass, so the frame and the pane take one pass each.
        for layer in scene.floats {
            frame.clear();
            self.append_pixmap(&mut frame, layer.chrome, (layer.at.0, top + layer.at.1));
            self.draw_frame(view, &frame, None);
            frame.clear();
            if let Some(pane) = &layer.pane {
                self.append_panes(&mut frame, std::slice::from_ref(pane), font, divider, false);
            }
            if let Some((veil, (x, y))) = layer.veil {
                self.append_pixmap(&mut frame, veil, (*x, top + y));
            }
            self.draw_frame(view, &frame, None);
        }
        frame.clear();
        self.append_top(&mut frame, scene, top);
        self.draw_frame(view, &frame, None);
        self.spare = frame;
    }

    /// Append what goes over everything: `scene`'s `top` pixmaps and its
    /// popover.
    fn append_top(&mut self, frame: &mut FrameLists, scene: Scene, top: usize) {
        if let Some((pixmap, at)) = scene.page {
            self.append_pixmap(frame, pixmap, at);
        }
        for (pixmap, (x, y)) in scene.top {
            self.append_pixmap(frame, pixmap, (*x, top + y));
        }
        if let Some((pixmap, at)) = scene.pop {
            self.append_pixmap(frame, pixmap, at);
        }
    }

    /// Append an attached window's top strip or body: its pixels as one
    /// image quad at window pixel `at`, uploaded only when they change.
    /// Returns whether it was.
    fn append_pixmap(
        &mut self,
        frame: &mut FrameLists,
        strip: &Pixmap,
        at: (usize, usize),
    ) -> bool {
        let (w, h, hash) = strip.fingerprint();
        let key = (4u8, hash, ((w as u64) << 32) | h as u64);
        let bind = match self.img_cache.get(&key) {
            Some(bind) => Some(Rc::clone(bind)),
            None => {
                let pixels: Vec<Option<u32>> = strip
                    .pixels()
                    .iter()
                    .map(|&p| (p != super::paint::CLEAR).then_some(p))
                    .collect();
                self.image_texture(key, w, h, &pixels, strip.opacity)
            }
        };
        let Some(bind) = bind else {
            return false;
        };
        frame.images.push((
            bind,
            ImgInstance {
                col: at.0 as i32,
                row: at.1 as i32,
                cols: w as u32,
                rows: h as u32,
                uv: [0.0, 0.0, 1.0, 1.0],
                screen: 1,
                off: 0,
            },
        ));
        true
    }

    /// Append both bars, drawn in the UI font `ui`. They never overlap the
    /// panes, so their order against the grid's instances doesn't matter.
    fn append_bars(
        &mut self,
        frame: &mut FrameLists,
        width: u32,
        chrome: &[Cell],
        status: &[Cell],
        ui: &mut FontCache,
        bar_bg: u32,
    ) {
        // The strip-colored band above the chrome (see `render::bar_inset`):
        // a full-width bar-cell quad at the window's top edge, exempt from
        // the bar-inset shift via deco bit 7. Drawn before the chrome cells,
        // so they overpaint everything below the inset.
        if !chrome.is_empty() {
            let (rect, _) = self.tile_for_bar_char(' ', Style::Regular, ui);
            let span = width.div_ceil(ui.cell_size().0.max(1) as u32);
            frame.base.push(Self::base_inst(
                0,
                0,
                span,
                rect,
                bar_bg,
                bar_bg,
                0,
                0,
                32 | 128,
                0,
            ));
        }
        self.append_chrome(frame, chrome, ui);
        self.append_status(frame, status, ui);
    }

    /// Every pane instance of one frame with divider gaps, as
    /// [`Self::append_panes`] builds them.
    #[cfg(test)]
    fn frame_lists(
        &mut self,
        panes: &[PaneFrame],
        font: &mut FontCache,
        divider: u32,
    ) -> FrameLists {
        let mut frame = std::mem::take(&mut self.spare);
        frame.clear();
        self.append_panes(&mut frame, panes, font, divider, true);
        frame
    }

    /// Append every pane instance of one frame, as [`Self::render_panes`]
    /// draws it (the bars come after, from [`Self::append_bars`]); with
    /// `divider_gaps`, the gaps between panes show `divider`.
    fn append_panes(
        &mut self,
        frame: &mut FrameLists,
        panes: &[PaneFrame],
        font: &mut FontCache,
        divider: u32,
        divider_gaps: bool,
    ) {
        // The clear paints the padding band (and slack) in the terminal
        // background; gaps *between* panes still show the divider, via a
        // divider-colored fill under the panes' bounding box (the grids
        // overpaint everything except the gaps).
        if let (true, Some(x1), Some(y0), Some(y1)) = (
            divider_gaps,
            panes.iter().map(|p| p.col0 + p.grid.cols).max(),
            panes.iter().map(|p| p.row0).min(),
            panes.iter().map(|p| p.row0 + p.grid.rows).max(),
        ) {
            let (rect, _) = self.tile_for_char(' ', Style::Regular, font);
            for row in y0..y1 {
                frame.base.push(Self::base_inst(
                    0, row as u32, x1 as u32, rect, divider, divider, 0, 0, 0, 0,
                ));
            }
        }
        let mut cache = std::mem::take(&mut self.row_cache);
        cache.resize_with(panes.len(), PaneRows::default);
        for (p, rows) in panes.iter().zip(&mut cache) {
            let start = (frame.base.len(), frame.overlay.len(), frame.images.len());
            self.append_grid(frame, p, rows, font);
            // Cursor-trail ghosts (G36): solid cursor-colored fills on the
            // blended overlay layer, mirroring the CPU renderer's draw_trail.
            for &(col, row, alpha) in &p.trail {
                if col >= p.grid.cols || row >= p.grid.rows {
                    continue;
                }
                frame.overlay.push(Instance {
                    col: (p.col0 + col) as u32,
                    row: (p.row0 + row) as u32,
                    span: 1,
                    uv_xy: 0,
                    uv_wh: 0,
                    fg: p.grid.cursor_color,
                    bg: 0,
                    curs: (alpha.clamp(0.0, 1.0) * 255.0) as u32,
                    ccol: 0,
                    deco: 0,
                    dcol: 0,
                    kind: 2,
                    off: 0,
                });
            }
            // Command gutter marks: kind-3 overlay stripes, positioned by
            // the vertex shader just left of the pane's first column
            // (mirrors the CPU renderer's `draw_marks`).
            for &(row, color) in &p.marks {
                if row >= p.grid.rows {
                    continue;
                }
                frame.overlay.push(Instance {
                    col: p.col0 as u32,
                    row: (p.row0 + row) as u32,
                    span: 1,
                    uv_xy: 0,
                    uv_wh: 0,
                    fg: color,
                    bg: 0,
                    curs: 255,
                    ccol: 0,
                    deco: 0,
                    dcol: 0,
                    kind: 3,
                    off: 0,
                });
            }
            frame.offset(start, p.px);
        }
        cache.truncate(panes.len());
        self.row_cache = cache;
    }

    /// Submit the frame: base cells (opaque), overlay glyphs (blended), then
    /// image quads (blended, grouped by texture), clearing to `clear`.
    fn draw_frame(&mut self, view: &wgpu::TextureView, frame: &FrameLists, clear: Option<u32>) {
        let (device, queue) = (&self.device, &self.queue);
        let base = self
            .base_buf
            .upload(device, queue, bytemuck::cast_slice(&frame.base));
        let overlay = self
            .overlay_buf
            .upload(device, queue, bytemuck::cast_slice(&frame.overlay));
        let img_insts: Vec<ImgInstance> = frame.images.iter().map(|(_, i)| *i).collect();
        let images = self
            .img_buf
            .upload(device, queue, bytemuck::cast_slice(&img_insts));
        // `None` draws over what the last pass left.
        let load = match clear {
            Some(clear) => wgpu::LoadOp::Clear(wgpu::Color {
                r: ((clear >> 16) & 0xff) as f64 / 255.0,
                g: ((clear >> 8) & 0xff) as f64 / 255.0,
                b: (clear & 0xff) as f64 / 255.0,
                a: self.opacity as f64,
            }),
            None => wgpu::LoadOp::Load,
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cells pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            let under = usize::from(frame.backdrop);
            if let (Some(images), true) = (&images, frame.backdrop) {
                pass.set_pipeline(&self.img_pipeline);
                pass.set_vertex_buffer(0, *images);
                pass.set_bind_group(1, frame.images[0].0.as_ref(), &[]);
                pass.draw(0..6, 0..1);
            }
            if let Some(base) = base {
                pass.set_pipeline(&self.base_pipeline);
                pass.set_vertex_buffer(0, base);
                pass.draw(0..6, 0..frame.base.len() as u32);
            }
            if let Some(overlay) = overlay {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_vertex_buffer(0, overlay);
                pass.draw(0..6, 0..frame.overlay.len() as u32);
            }
            if let Some(images) = images {
                pass.set_pipeline(&self.img_pipeline);
                pass.set_vertex_buffer(0, images);
                for (i, (bind, _)) in frame.images.iter().enumerate().skip(under) {
                    pass.set_bind_group(1, bind.as_ref(), &[]);
                    pass.draw(0..6, i as u32..i as u32 + 1);
                }
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// The per-frame draw lists the three layers accumulate into.
#[derive(Default)]
struct FrameLists {
    base: Vec<Instance>,
    overlay: Vec<Instance>,
    images: Vec<(Rc<wgpu::BindGroup>, ImgInstance)>,
    /// `images[0]` is an attached window's body, drawn under the cells.
    backdrop: bool,
}

impl FrameLists {
    /// Empty every list, keeping its capacity.
    fn clear(&mut self) {
        self.base.clear();
        self.overlay.clear();
        self.images.clear();
        self.backdrop = false;
    }

    /// Move what was appended since `start` (base, overlay and image
    /// lengths) by `px` pixels.
    fn offset(&mut self, start: (usize, usize, usize), px: (usize, usize)) {
        if px == (0, 0) {
            return;
        }
        let off = ((px.0.min(0xFFFF) as u32) << 16) | px.1.min(0xFFFF) as u32;
        for i in self.base[start.0..]
            .iter_mut()
            .chain(&mut self.overlay[start.1..])
        {
            i.off = off;
        }
        for (_, i) in &mut self.images[start.2..] {
            i.off = off;
        }
    }
}

/// A vertex buffer kept across frames and rewritten in place; it is
/// reallocated only when a frame needs more room than it has.
struct InstanceBuffer {
    label: &'static str,
    buf: Option<wgpu::Buffer>,
}

impl InstanceBuffer {
    fn new(label: &'static str) -> Self {
        InstanceBuffer { label, buf: None }
    }

    /// Write `bytes` at the start and return the slice they fill, or `None`
    /// when there is nothing to draw.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
    ) -> Option<wgpu::BufferSlice<'_>> {
        let len = bytes.len() as u64;
        if len == 0 {
            return None;
        }
        let have = self.buf.as_ref().map_or(0, wgpu::Buffer::size);
        if let Some(size) = grown_size(have, len) {
            self.buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buf = self.buf.as_ref()?;
        queue.write_buffer(buf, 0, bytes);
        Some(buf.slice(..len))
    }
}

/// The size to reallocate an instance buffer of `have` bytes to so it holds
/// `need`, or `None` when it already does: the next power of two, at least
/// 4 KiB, so a growing session reallocates a handful of times, not per frame.
fn grown_size(have: u64, need: u64) -> Option<u64> {
    (need > have).then(|| need.next_power_of_two().max(4096))
}

/// Pack a cell's underline/strikethrough/overline state into the `Instance::deco` bits
/// and pick the stripe color: `underline_color` when SGR 58 set it and `plain`
/// (the cell isn't under the cursor, a selection, or a search highlight —
/// those already swapped `fg` to something that should win instead).
/// `hovered` (a Ctrl-hovered hyperlink's cell, G22) forces a plain straight
/// underline in `fg`, overriding the cell's own SGR underline attribute —
/// it's a click affordance, not a text style, so it never takes
/// `underline_color`.
fn deco_for(flags: u32, underline_color: u32, fg: u32, plain: bool, hovered: bool) -> (u32, u32) {
    let mut deco = 0u32;
    if flags & ATTR_STRIKE != 0 {
        deco |= 8;
    }
    if flags & ATTR_OVERLINE != 0 {
        deco |= 16;
    }
    if hovered {
        deco |= 1; // Straight
    } else if flags & ATTR_UNDERLINE != 0 {
        deco |= match UnderlineStyle::from_attrs(flags) {
            UnderlineStyle::Straight => 1,
            UnderlineStyle::Double => 2,
            UnderlineStyle::Curly => 3,
            UnderlineStyle::Dotted => 4,
            UnderlineStyle::Dashed => 5,
        };
    }
    let dcol = if plain && !hovered && flags & ATTR_UNDERLINE_COLOR != 0 {
        underline_color
    } else {
        fg
    };
    (deco, dcol)
}

/// The windowed GPU renderer: a `GpuCore` presenting to a `wgpu` surface.
pub(crate) struct GpuRenderer {
    core: GpuCore,
    surface: wgpu::Surface<'static>,
    configured: (u32, u32),
    /// The user's post-process shader, when one is set and compiled.
    post: Option<PostFx>,
}

impl GpuRenderer {
    pub(crate) fn new(
        window: Arc<Window>,
        font: &mut FontCache,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window)?;
        let core = GpuCore::new(&instance, Some(&surface), font).ok_or("no GPU adapter")?;
        Ok(GpuRenderer {
            core,
            surface,
            configured: (0, 0),
            post: None,
        })
    }
}

impl Renderer for GpuRenderer {
    fn backend(&self) -> &'static str {
        if self.core.software {
            "CPU (software)"
        } else {
            "GPU"
        }
    }

    fn render(
        &mut self,
        panes: &[super::render::PaneFrame],
        chrome: &[Cell],
        scene: Scene,
        status: &[Cell],
        font: &mut FontCache,
        ui: &mut FontCache,
        width: u32,
        height: u32,
        divider: u32,
        bg: u32,
        bar_bg: u32,
        pad: usize,
    ) {
        if width == 0 || height == 0 {
            return;
        }
        // wgpu rejects a surface whose width or height exceeds the device's max
        // 2D texture size (the surface is texture-backed), so clamp and shadow.
        // A window dragged past that limit renders cropped instead of panicking.
        let max = self.core.device.limits().max_texture_dimension_2d;
        let width = width.min(max);
        let height = height.min(max);
        if self.configured != (width, height) {
            self.surface.configure(
                &self.core.device,
                &wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format: self.core.format,
                    width,
                    height,
                    present_mode: wgpu::PresentMode::Fifo,
                    desired_maximum_frame_latency: 2,
                    alpha_mode: self
                        .core
                        .alpha_mode
                        .unwrap_or(wgpu::CompositeAlphaMode::Auto),
                    view_formats: vec![],
                },
            );
            self.configured = (width, height);
        }
        let Ok(frame) = self.surface.get_current_texture() else {
            return;
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        // With a shader the frame goes to an offscreen texture first.
        let target = match &mut self.post {
            Some(post) => post.target(&self.core.device, (width, height)),
            None => &view,
        };
        self.core.render_panes(
            target, width, height, panes, chrome, scene, status, font, ui, divider, bg, bar_bg, pad,
        );
        if let Some(post) = &self.post {
            post.present(&self.core.device, &self.core.queue, &view);
        }
        frame.present();
    }

    fn set_shader(&mut self, source: Option<&str>) -> Result<(), String> {
        self.post = None;
        let Some(source) = source else {
            return Ok(());
        };
        self.post = Some(PostFx::new(&self.core.device, self.core.format, source)?);
        Ok(())
    }

    fn set_opacity(&mut self, opacity: f32) {
        self.core.set_opacity(opacity);
    }

    fn supports_opacity(&self) -> bool {
        true
    }

    /// The surface presents with `PresentMode::Fifo`, which blocks to vsync.
    fn waits_for_vsync(&self) -> bool {
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::AnsiParser;

    #[test]
    fn deco_for_hover_forces_a_straight_underline_in_fg() {
        // No SGR underline (flags = 0) at all — hover still underlines.
        assert_eq!(deco_for(0, 0x0000FF, 0xFF0000, true, true), (1, 0xFF0000));
        // Already SGR-underlined with a colored underline (58) set — hover
        // still overrides to plain fg, not underline_color.
        let flags = ATTR_UNDERLINE | ATTR_UNDERLINE_COLOR;
        assert_eq!(
            deco_for(flags, 0x0000FF, 0xFF0000, true, true),
            (1, 0xFF0000)
        );
        // Not hovered: ordinary SGR-underline-color behavior is unchanged.
        assert_eq!(
            deco_for(flags, 0x0000FF, 0xFF0000, true, false),
            (1, 0x0000FF)
        );
    }

    #[test]
    fn deco_for_colours_every_underline_style_and_flags_overline() {
        for style in [UnderlineStyle::Straight, UnderlineStyle::Double] {
            let flags = style.pack_into(ATTR_UNDERLINE | ATTR_UNDERLINE_COLOR);
            let (deco, dcol) = deco_for(flags, 0x0087FF, 0xFFFFFF, true, false);
            assert_eq!(dcol, 0x0087FF, "{style:?}");
            assert_ne!(deco & 7, 0, "{style:?}");
        }
        let (deco, _) = deco_for(ATTR_OVERLINE, 0, 0xFFFFFF, true, false);
        assert_eq!(deco, 16);
    }

    /// The adapter, WGSL shader, render pipeline, and glyph atlas all build.
    /// Skips cleanly when no font or no wgpu adapter is available. Covers the
    /// bulk of the GPU path; the actual draw is exercised by the ignored
    /// `gpu_renders_to_texture`.
    #[test]
    fn gpu_core_builds() {
        let Some(bytes) = super::super::font::load_default_font(None) else {
            eprintln!("no system font; skipping GPU core test");
            return;
        };
        let mut font = FontCache::new(
            super::super::font::FontSet {
                regular: bytes,
                ..Default::default()
            },
            16.0,
            false,
        )
        .unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let Some(core) = GpuCore::new(&instance, None, &mut font) else {
            eprintln!("no wgpu adapter; skipping GPU core test");
            return;
        };
        assert!(core.cell_w > 0 && core.cell_h > 0);
        assert_eq!(core.format, wgpu::TextureFormat::Rgba8Unorm);
        // No compatible_surface (headless/test path): nothing to negotiate
        // alpha compositing with.
        assert_eq!(core.alpha_mode, None);
    }

    /// Builds a headless core, or `None` (with a note) when the environment
    /// has no usable font or wgpu adapter — tests skip cleanly in that case.
    fn headless_core() -> Option<(GpuCore, FontCache)> {
        let Some(bytes) = super::super::font::load_default_font(None) else {
            eprintln!("no system font; skipping GPU core test");
            return None;
        };
        let mut font = FontCache::new(
            super::super::font::FontSet {
                regular: bytes,
                ..Default::default()
            },
            16.0,
            false,
        )
        .unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let Some(core) = GpuCore::new(&instance, None, &mut font) else {
            eprintln!("no wgpu adapter; skipping GPU core test");
            return None;
        };
        Some((core, font))
    }

    /// The shelf allocator packs left-to-right, wraps to a new shelf at the
    /// row edge, and reports exhaustion (`None`) instead of overflowing.
    #[test]
    fn shelf_allocator_packs_wraps_and_exhausts() {
        let Some((mut core, _font)) = headless_core() else {
            return;
        };
        // The blank tile is pre-reserved at the atlas origin.
        let blank = core.tiles[&TileKey::Char(' ', Style::Regular)];
        assert_eq!((blank.0, blank.1), (0, 0));
        assert_eq!((blank.2, blank.3), (core.cell_w, core.cell_h));

        // Sequential allocations advance along the shelf...
        let (x1, y1) = core.alloc_shelf(core.cell_w, core.cell_h).unwrap();
        let (x2, y2) = core.alloc_shelf(core.cell_w, core.cell_h).unwrap();
        assert_eq!(y1, y2);
        assert_eq!(x2, x1 + core.cell_w);

        // ...an allocation that can't fit wraps to the next shelf...
        let (x3, y3) = core.alloc_shelf(core.atlas_w, core.cell_h).unwrap();
        assert_eq!((x3, y3), (0, y1 + core.cell_h));

        // ...and a full atlas yields None rather than clipping.
        core.shelf_y = core.atlas_h;
        assert_eq!(core.alloc_shelf(core.cell_w, core.cell_h), None);
        // upload_tile then falls back to the pre-reserved blank rect.
        let g = Glyph {
            width: 0,
            height: 0,
            left: 0,
            top: 0,
            coverage: vec![],
            color: None,
        };
        assert_eq!(
            core.upload_tile(TileKey::Char('q', Style::Bold), &g, 1, 0),
            blank
        );
    }

    /// A tile taller than the current shelf (a bar glyph under a smaller
    /// zoomed grid font, or the reverse) opens a new shelf instead of
    /// overlapping the next one.
    #[test]
    fn taller_tiles_start_a_new_shelf() {
        let Some((mut core, _font)) = headless_core() else {
            return;
        };
        let h = core.cell_h;
        let (_, y1) = core.alloc_shelf(4, h).unwrap();
        let (x2, y2) = core.alloc_shelf(4, h + 5).unwrap();
        assert_eq!((x2, y2), (0, y1 + h), "taller tile wraps");
        let (x3, y3) = core.alloc_shelf(4, h).unwrap();
        assert_eq!((x3, y3), (4, y2), "a shorter tile shares the tall shelf");
        let (x4, y4) = core.alloc_shelf(core.atlas_w, h).unwrap();
        assert_eq!(
            (x4, y4),
            (0, y2 + h + 5),
            "the next shelf clears the tall one"
        );
    }

    /// Bar glyphs come from the UI font at its own cell size, keyed apart
    /// from the grid font's glyphs.
    #[test]
    fn bar_tiles_use_the_ui_font_cell() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let Some(bytes) = super::super::font::load_default_font(None) else {
            return;
        };
        let set = super::super::font::FontSet {
            regular: bytes,
            ..Default::default()
        };
        let mut ui = FontCache::new(set, 10.0, false).unwrap();
        let (bw, bh) = ui.cell_size();
        let (bar, _) = core.tile_for_bar_char('a', Style::Regular, &mut ui);
        assert_eq!((bar.2, bar.3), (bw as u32, bh as u32));
        let (grid, _) = core.tile_for_char('a', Style::Regular, &mut font);
        assert_eq!((grid.2, grid.3), (core.cell_w, core.cell_h));
        assert_ne!((bar.0, bar.1), (grid.0, grid.1), "separate tiles");
    }

    /// Wide (two-column) characters get a two-cell tile so CJK/emoji glyphs
    /// aren't clipped to their lead cell; the rect is cached per (char, style).
    #[test]
    fn wide_chars_get_two_cell_tiles_and_cache_hits() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let (wide, _) = core.tile_for_char('好', Style::Regular, &mut font);
        assert_eq!(wide.2, 2 * core.cell_w, "wide glyph tile spans two cells");
        let (narrow, _) = core.tile_for_char('a', Style::Regular, &mut font);
        assert_eq!(narrow.2, core.cell_w, "narrow glyph tile spans one cell");
        // Same key returns the cached rect without a new allocation.
        let shelf = (core.shelf_x, core.shelf_y);
        let (again, _) = core.tile_for_char('好', Style::Regular, &mut font);
        assert_eq!(again, wide);
        assert_eq!((core.shelf_x, core.shelf_y), shelf);
    }

    #[test]
    fn set_opacity_clamps_to_unit_range() {
        let Some(bytes) = super::super::font::load_default_font(None) else {
            eprintln!("no system font; skipping GPU core test");
            return;
        };
        let mut font = FontCache::new(
            super::super::font::FontSet {
                regular: bytes,
                ..Default::default()
            },
            16.0,
            false,
        )
        .unwrap();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let Some(mut core) = GpuCore::new(&instance, None, &mut font) else {
            eprintln!("no wgpu adapter; skipping GPU core test");
            return;
        };
        assert_eq!(core.opacity, 1.0);
        core.set_opacity(0.5);
        assert_eq!(core.opacity, 0.5);
        core.set_opacity(-1.0);
        assert_eq!(core.opacity, 0.0);
        core.set_opacity(2.0);
        assert_eq!(core.opacity, 1.0);
    }

    /// Render `grid` to an offscreen texture of exactly its size and read
    /// the pixels back as tightly packed RGBA rows.
    fn render_pixels(core: &mut GpuCore, font: &mut FontCache, grid: &Grid) -> Vec<u8> {
        let (w, h) = (
            core.cell_w * grid.cols as u32,
            core.cell_h * grid.rows as u32,
        );
        let target = core.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        core.render(&view, w, h, grid, &[], font, true);

        let bytes_per_row = (w * 4).next_multiple_of(256);
        let readback = core.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (bytes_per_row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = core
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        enc.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &readback,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        core.queue.submit([enc.finish()]);
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        core.device.poll(wgpu::Maintain::Wait);
        let data = readback.slice(..).get_mapped_range();
        data.chunks(bytes_per_row as usize)
            .flat_map(|row| &row[..(w * 4) as usize])
            .copied()
            .collect()
    }

    /// A grid of `cols`x`rows` after `bytes`.
    fn grid_after(cols: usize, rows: usize, bytes: &[u8]) -> Grid {
        let mut grid = Grid::new(cols, rows);
        AnsiParser::new().advance(&mut grid, bytes);
        grid
    }

    /// Full render-to-texture + readback: a blank blue cell should read back as
    /// blue. Ignored by default because the software drivers in headless CI/WSL
    /// (lavapipe, dzn) segfault during draw/submit; run with `--ignored` on a
    /// machine with a working GPU/Vulkan adapter.
    #[test]
    #[ignore = "render+readback needs a working GPU adapter; lavapipe/dzn crash headless"]
    fn gpu_renders_to_texture() {
        let (mut core, mut font) = headless_core().expect("adapter");
        let grid = grid_after(1, 1, b"\x1b[48;2;0;0;255m ");
        let data = render_pixels(&mut core, &mut font, &grid);
        assert_eq!([data[0], data[1], data[2]], [0, 0, 255]);
    }

    /// The instance buffers persist across frames: a bigger frame regrows
    /// them, and a smaller one after it draws only its own instances, not
    /// the bigger frame's left past its end. Each frame reads back the same
    /// pixels a fresh core renders, and the base buffer's allocation, read
    /// after each frame, is replaced once and then kept. Ignored like
    /// `gpu_renders_to_texture`.
    #[test]
    #[ignore = "render+readback needs a working GPU adapter; lavapipe/dzn crash headless"]
    fn reused_instance_buffers_render_what_fresh_ones_do() {
        let (mut core, mut font) = headless_core().expect("adapter");
        let small = grid_after(2, 1, b"\x1b[48;2;0;0;255m \x1b[4mx");
        let big = grid_after(60, 40, &b"\x1b[41mlorem \x1b[4;32mipsum ".repeat(300));
        let mut frames = Vec::new();
        let mut bufs = Vec::new();
        for grid in [&small, &big, &small] {
            frames.push(render_pixels(&mut core, &mut font, grid));
            bufs.push(buffer_identity(&core.base_buf).expect("base layer drawn"));
        }
        let [(small_id, small_size), (big_id, big_size), after] = [bufs[0], bufs[1], bufs[2]];
        assert_eq!(small_size, 4096, "the small frame fits the minimum size");
        assert!(
            big_size > 4096 && big_id != small_id,
            "the big frame regrew the buffer"
        );
        assert_eq!(
            after,
            (big_id, big_size),
            "the small frame kept the big buffer"
        );
        for (n, grid) in [&small, &big, &small].into_iter().enumerate() {
            let (mut fresh, mut font) = headless_core().expect("adapter");
            let want = render_pixels(&mut fresh, &mut font, grid);
            assert!(frames[n] == want, "frame {n} differs from a fresh render");
        }
    }

    /// The live allocation behind an instance buffer and its size, if any.
    fn buffer_identity(b: &InstanceBuffer) -> Option<(wgpu::Id<wgpu::Buffer>, u64)> {
        b.buf.as_ref().map(|buf| (buf.global_id(), buf.size()))
    }

    /// A buffer regrows to the next power of two (at least 4 KiB) only when
    /// a frame outgrows it.
    #[test]
    fn instance_buffers_grow_by_powers_of_two_only_when_outgrown() {
        assert_eq!(grown_size(0, 48), Some(4096));
        assert_eq!(grown_size(4096, 4096), None);
        assert_eq!(grown_size(4096, 100), None);
        assert_eq!(grown_size(4096, 4097), Some(8192));
        assert_eq!(grown_size(8192, 70_000), Some(131_072));
    }

    /// A generated session (writes, cursor and view moves, selections, hover,
    /// trail, focus) over two panes: every frame built from the row cache
    /// equals one built from scratch.
    #[test]
    fn cached_rows_replay_what_a_rebuild_makes() {
        use super::super::damage::tests::{Extras, Rng, panes, step};
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        let mut grids = vec![
            (Grid::new(14, 6), AnsiParser::new()),
            (Grid::new(9, 5), AnsiParser::new()),
        ];
        let mut x = Extras {
            cursor_on: true,
            focused: true,
            hover: None,
            trail: None,
        };
        for n in 0..600 {
            step(&mut rng, &mut grids, &mut x);
            let views: Vec<_> = grids.iter().map(|(g, _)| g.frame_view()).collect();
            let panes = panes(&views, x);
            let cached = core.frame_lists(&panes, &mut font, 1);
            let kept = std::mem::take(&mut core.row_cache);
            let fresh = core.frame_lists(&panes, &mut font, 1);
            core.row_cache = kept;
            assert_eq!(cached.base, fresh.base, "frame {n}: base instances");
            assert_eq!(
                cached.overlay, fresh.overlay,
                "frame {n}: overlay instances"
            );
        }
    }

    /// The base instances of a one-pane, one-row frame of `grid`.
    fn row_instances(core: &mut GpuCore, font: &mut FontCache, grid: &Grid) -> Vec<Instance> {
        let v = grid.frame_view();
        let pane = PaneFrame {
            grid: &v,
            col0: 0,
            row0: 0,
            px: (0, 0),
            focused: false,
            cursor_on: false,
            trail: Vec::new(),
            hover_link: None,
            marks: Vec::new(),
            search: SearchColors::default(),
        };
        let frame = core.frame_lists(&[pane], font, 1);
        frame.base.into_iter().filter(|i| i.row == 0).collect()
    }

    #[test]
    fn double_height_halves_sample_half_the_tile_and_split_decorations() {
        let rect = (10, 20, 8, 17);
        assert_eq!(half_tile(rect, LineAttr::Single), rect);
        assert_eq!(half_tile(rect, LineAttr::DoubleWidth), rect);
        assert_eq!(half_tile(rect, LineAttr::DoubleTop), (10, 20, 8, 8));
        assert_eq!(half_tile(rect, LineAttr::DoubleBottom), (10, 28, 8, 9));
        // Underline (bits 0-2) on the bottom half; strike and overline on
        // the top; layout bits (6, 7) on both.
        let deco = 1 | DECO_STRIKE | DECO_OVERLINE | 64;
        assert_eq!(
            half_deco(deco, LineAttr::DoubleTop),
            DECO_STRIKE | DECO_OVERLINE | 64
        );
        assert_eq!(half_deco(deco, LineAttr::DoubleBottom), 1 | 64);
        assert_eq!(half_deco(deco, LineAttr::DoubleWidth), deco);
    }

    #[test]
    fn double_width_row_emits_two_column_quads() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let mut g = Grid::new(6, 1);
        AnsiParser::new().advance(&mut g, b"\x1b#6XYZ");
        let base = row_instances(&mut core, &mut font, &g);
        for col in [0, 2, 4] {
            assert!(
                base.iter().any(|i| i.col == col && i.span == 2),
                "cell at column {col}: {base:?}"
            );
        }
    }

    #[test]
    fn widened_vs16_cluster_quad_spans_both_columns() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let mut g = Grid::new(4, 1);
        AnsiParser::new().advance(&mut g, "\x1b[?2027h\x1b[48;2;0;0;255m❤\u{fe0f}".as_bytes());
        let base = row_instances(&mut core, &mut font, &g);
        let head = base.iter().rfind(|i| i.col == 0).expect("head cell");
        assert_eq!((head.span, head.bg), (2, 0x0000FF), "{base:?}");
        // The tile is two cells wide, so the narrow glyph is not stretched.
        let cell_w = core.cell_w;
        assert_eq!(head.uv_wh >> 16, 2 * cell_w, "two-cell tile");
    }

    #[test]
    fn combining_mark_adds_an_overlay_glyph() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let overlays = |core: &mut GpuCore, font: &mut FontCache, text: &str| {
            let mut g = Grid::new(4, 1);
            AnsiParser::new().advance(&mut g, text.as_bytes());
            let v = g.frame_view();
            let pane = PaneFrame {
                grid: &v,
                col0: 0,
                row0: 0,
                px: (0, 0),
                focused: false,
                cursor_on: false,
                trail: Vec::new(),
                hover_link: None,
                marks: Vec::new(),
                search: SearchColors::default(),
            };
            let frame = core.frame_lists(&[pane], font, 1);
            frame
                .overlay
                .iter()
                .filter(|i| i.row == 0 && i.kind == 1)
                .count()
        };
        let bare = overlays(&mut core, &mut font, "e");
        assert_eq!(overlays(&mut core, &mut font, "e\u{301}"), bare + 1);
        // Concealed: the mark hides with its base.
        let hidden = overlays(&mut core, &mut font, "\x1b[8me");
        assert_eq!(overlays(&mut core, &mut font, "\x1b[8me\u{301}"), hidden);
    }

    #[test]
    fn concealed_wide_glyph_keeps_both_columns_background() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let (blank, _) = core.tile_for_char(' ', Style::Regular, &mut font);
        let mut g = Grid::new(4, 1);
        AnsiParser::new().advance(&mut g, "\x1b[48;2;0;0;255;8m\u{754c}".as_bytes());
        let base = row_instances(&mut core, &mut font, &g);
        // Skip the pane's background fill; the cells come after it.
        let lead = base.iter().rfind(|i| i.col == 0).expect("lead cell");
        assert!(!base.iter().any(|i| i.col == 1 && i.span == 1), "{base:?}");
        assert_eq!((lead.span, lead.bg), (2, 0x0000FF), "covers both columns");
        assert_eq!(
            (lead.uv_xy, lead.uv_wh),
            (blank.0 << 16 | blank.1, blank.2 << 16 | blank.3)
        );
    }

    #[test]
    fn concealed_arabic_draws_no_shaped_glyph() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let (blank, _) = core.tile_for_char(' ', Style::Regular, &mut font);
        let mut g = Grid::new(4, 1);
        g.bidi = true;
        AnsiParser::new().advance(&mut g, "\x1b[8m\u{628}\u{628}".as_bytes());
        // `glyph_char` is pinned without a font in `render::tests`; here a
        // font with no Arabic draws the shaped form as blank anyway.
        let shaped = g.frame_view().bidi_row(0).and_then(|b| b.shaped.clone());
        let form = shaped.and_then(|s| s[0]).expect("a shaped form");
        if core.tile_for_char(form, Style::Regular, &mut font).0 == blank {
            eprintln!("no Arabic glyph in the test font; nothing to tell apart");
        }
        let base = row_instances(&mut core, &mut font, &g);
        for i in base.iter().filter(|i| i.col < 2) {
            assert_eq!(
                (i.uv_xy, i.uv_wh),
                (blank.0 << 16 | blank.1, blank.2 << 16 | blank.3)
            );
        }
    }

    /// Unchanged rows replay their cached instances; a written row rebuilds.
    #[test]
    fn only_changed_rows_rebuild() {
        let Some((mut core, mut font)) = headless_core() else {
            return;
        };
        let mut g = Grid::new(10, 3);
        let mut p = AnsiParser::new();
        p.advance(&mut g, b"a\r\nb\r\nc\x1b[H");
        let pane = |v| PaneFrame {
            grid: v,
            col0: 0,
            row0: 0,
            px: (0, 0),
            focused: true,
            cursor_on: true,
            trail: Vec::new(),
            hover_link: None,
            marks: Vec::new(),
            search: SearchColors::default(),
        };
        let v = g.frame_view();
        core.frame_lists(&[pane(&v)], &mut font, 1);
        // Mark every cached instance, so a replay is visible.
        for row in core.row_cache[0].rows.iter_mut().flatten() {
            row.base.iter_mut().for_each(|i| i.dcol = 0xABCDEF);
        }
        // Row 2 changes; the cursor stays on row 0.
        p.advance(&mut g, b"\x1b[3;1Hz\x1b[H");
        let v = g.frame_view();
        let frame = core.frame_lists(&[pane(&v)], &mut font, 1);
        // The divider fill under the panes is never cached.
        let marked = |row: u32| {
            frame
                .base
                .iter()
                .any(|i| i.row == row && i.dcol == 0xABCDEF)
        };
        assert!(marked(0) && marked(1), "unchanged rows replay");
        assert!(!marked(2), "the written row rebuilds");
    }
}
