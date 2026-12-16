// One instance is three vec4s: `rect` (x, y, w, h in px), `a` and `b`.
//   quad / border: a = (radius, width, is_border, 0)   b = (r, g, b, alpha)
//   glyph:         a = (atlas x, atlas y, 0, 0)        b = (r, g, b, 1)
//   image:         unused                              unused
//   glass:         a = (radius, refraction px, blur px, opacity)   b = (tint, rim, 0, 0), 0xRRGGBB as exact floats
// Every fragment is found by its pixel centre, as the CPU painter does, and
// the output alpha is the coverage, so the target's alpha says what was drawn.

struct View { size: vec4<f32> };
@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var picture: texture_2d<u32>;
// Glass: the backdrop at a quarter and an eighth of the size, bilinear.
@group(1) @binding(2) var back_a: texture_2d<f32>;
@group(1) @binding(3) var back_b: texture_2d<f32>;
@group(1) @binding(4) var back_s: sampler;

struct In {
  @location(0) rect: vec4<f32>,
  @location(1) a: vec4<f32>,
  @location(2) b: vec4<f32>,
};
struct V {
  @builtin(position) pos: vec4<f32>,
  @location(0) @interpolate(flat) rect: vec4<f32>,
  @location(1) @interpolate(flat) a: vec4<f32>,
  @location(2) @interpolate(flat) b: vec4<f32>,
};

@vertex fn vs(@builtin(vertex_index) i: u32, v: In) -> V {
  var corner = array<vec2<f32>, 6>(
    vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
    vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
  // The whole pixels the rect touches, as the CPU painter visits them.
  let lo = floor(v.rect.xy);
  let hi = ceil(v.rect.xy + v.rect.zw);
  let p = lo + corner[i] * (hi - lo);
  var o: V;
  o.pos = vec4(p.x / view.size.x * 2.0 - 1.0, 1.0 - p.y / view.size.y * 2.0, 0.0, 1.0);
  o.rect = v.rect;
  o.a = v.a;
  o.b = v.b;
  return o;
}

// Signed distance to a rounded box's edge, negative inside.
fn box_distance(r: vec4<f32>, radius: f32, p: vec2<f32>) -> f32 {
  let h = r.zw * 0.5;
  let rad = max(min(radius, min(h.x, h.y)), 0.0);
  let q = abs(p - (r.xy + h)) - (h - vec2(rad));
  return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - rad;
}

@fragment fn fs_quad(i: V) -> @location(0) vec4<f32> {
  let d = box_distance(i.rect, i.a.x, i.pos.xy);
  var cover = clamp(0.5 - d, 0.0, 1.0);
  if (i.a.z > 0.5) {
    cover = max(cover - clamp(0.5 - d - i.a.y, 0.0, 1.0), 0.0);
  }
  return vec4(i.b.rgb, cover * i.b.w);
}

@fragment fn fs_glyph(i: V) -> @location(0) vec4<f32> {
  let at = vec2<i32>(i.a.xy) + vec2<i32>(floor(i.pos.xy - i.rect.xy));
  return vec4(i.b.rgb, textureLoad(atlas, at, 0).r);
}

@fragment fn fs_image(i: V) -> @location(0) vec4<f32> {
  let px = textureLoad(picture, vec2<i32>(floor(i.pos.xy - i.rect.xy)), 0).r;
  let c = vec3(f32((px >> 16u) & 255u), f32((px >> 8u) & 255u), f32(px & 255u)) / 255.0;
  return vec4(c, 1.0);
}

fn unpack(c: f32) -> vec3<f32> {
  let v = u32(c);
  return vec3(f32((v >> 16u) & 255u), f32((v >> 8u) & 255u), f32(v & 255u)) / 255.0;
}

// Glass: the backdrop blurred, bent towards the inside near the edge (red a
// little more than blue), tinted by `opacity`, with a rim light from the top left.
@fragment fn fs_glass(i: V) -> @location(0) vec4<f32> {
  let r = i.a.x;
  let d = box_distance(i.rect, r, i.pos.xy);
  let cover = clamp(0.5 - d, 0.0, 1.0);
  let e = vec2(1.0, 0.0);
  let g = normalize(vec2(
    box_distance(i.rect, r, i.pos.xy + e.xy) - box_distance(i.rect, r, i.pos.xy - e.xy),
    box_distance(i.rect, r, i.pos.xy + e.yx) - box_distance(i.rect, r, i.pos.xy - e.yx)) + vec2(1e-5));
  let band = 16.0;
  let t = clamp(1.0 + d / band, 0.0, 1.0);
  let off = -g * (t * t) * i.a.y;
  let mixv = clamp(i.a.z / 24.0, 0.0, 1.0);
  var col = vec3<f32>(0.0);
  for (var k = 0; k < 3; k = k + 1) {
    let uv = (i.pos.xy + off * (1.0 + 0.12 * f32(1 - k))) / view.size.xy;
    let a = textureSampleLevel(back_a, back_s, uv, 0.0).rgb;
    let b = textureSampleLevel(back_b, back_s, uv, 0.0).rgb;
    col[k] = mix(a, b, mixv)[k];
  }
  col = mix(col, unpack(i.b.x), i.a.w);
  let light = 0.5 + 0.5 * dot(g, normalize(vec2<f32>(-0.6, -0.8)));
  let rim = pow(t, 3.0) * (0.15 + 0.55 * light);
  col = mix(col, unpack(i.b.y), clamp(rim, 0.0, 1.0));
  return vec4(col, cover);
}
