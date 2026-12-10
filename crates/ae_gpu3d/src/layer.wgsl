// Copies the lit scene color from the G-buffer into a window layer
// (upscaling it smoothly when the scene renders below the window size),
// adds the bloom, then clamps to 0..1, stored like cell colors (no sRGB
// conversion).

struct Params {
    p: vec4<f32>,      // x = bloom strength (0 = off), yz = output size
    place: vec4<f32>,  // the picture's rectangle in the layer (x, y, w, h px)
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var bloom: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> u: Params;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the target.
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // At the same size this lands on texel centers: an exact copy.
    let uv = (pos.xy - u.place.xy) / u.place.zw;
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    var c = textureSampleLevel(src, samp, uv, 0.0).rgb;
    if (u.p.x > 0.0) {
        c = c + textureSampleLevel(bloom, samp, uv, 0.0).rgb * u.p.x;
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
