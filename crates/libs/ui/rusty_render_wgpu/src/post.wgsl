// Full-window passes for glass: one half-size step of the blur chain, and the
// copy of the finished scene onto the caller's target.

struct Step { texel: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> stepu: Step;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

struct F { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs_full(@builtin(vertex_index) i: u32) -> F {
  let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
  var o: F;
  o.pos = vec4(p * 2.0 - 1.0, 0.0, 1.0);
  o.uv = vec2(p.x, 1.0 - p.y);
  return o;
}

// Four bilinear taps, each half a source texel off centre: a 2x2 box average.
@fragment fn fs_down(i: F) -> @location(0) vec4<f32> {
  let t = stepu.texel;
  let a = textureSampleLevel(src, smp, i.uv + vec2(-t.x, -t.y), 0.0);
  let b = textureSampleLevel(src, smp, i.uv + vec2(t.x, -t.y), 0.0);
  let c = textureSampleLevel(src, smp, i.uv + vec2(-t.x, t.y), 0.0);
  let d = textureSampleLevel(src, smp, i.uv + vec2(t.x, t.y), 0.0);
  return (a + b + c + d) * 0.25;
}

@fragment fn fs_blit(i: F) -> @location(0) vec4<f32> {
  return textureLoad(src, vec2<i32>(i.pos.xy), 0);
}
