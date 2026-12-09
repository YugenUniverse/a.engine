// Bloom for the pixel output: light above a threshold, blurred at quarter
// resolution (Gaussian, separable), added back by the layer pass.

struct Params {
    p: vec4<f32>,   // x = threshold, y = sigma (quarter-res pixels), z = taps, w = source downscale
};

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;   // linear, clamp

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

// Average a 4×4 block of the full-resolution scene with four bilinear
// taps (each averages 2×2), keep what is above the threshold (soft knee
// so the halo has no hard rim).
@fragment
fn fs_extract(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(src));
    let k = u.p.w;
    let o = (floor(pos.xy) * k) * texel;
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < 2; y = y + 1) {
        for (var x = 0; x < 2; x = x + 1) {
            let c = o + (vec2<f32>(f32(x), f32(y)) * 2.0 + 1.0) * texel;
            sum = sum + textureSampleLevel(src, samp, c, 0.0).rgb;
        }
    }
    let c = sum * 0.25;
    let peak = max(c.r, max(c.g, c.b));
    let over = max(peak - u.p.x, 0.0);
    return vec4<f32>(c * (over / max(peak, 1e-4)), 1.0);
}

// Gaussian with pairs of taps merged into one bilinear sample.
fn blur(pos: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(src));
    let uv = pos * texel;
    let sigma = max(u.p.y, 0.5);
    let taps = i32(u.p.z);
    let k = -1.0 / (2.0 * sigma * sigma);
    var sum = textureSampleLevel(src, samp, uv, 0.0).rgb;
    var wsum = 1.0;
    for (var i = 1; i <= taps; i = i + 2) {
        let w1 = exp(f32(i * i) * k);
        let w2 = exp(f32((i + 1) * (i + 1)) * k);
        let w = w1 + w2;
        let off = (f32(i) * w1 + f32(i + 1) * w2) / w;
        let d = dir * off * texel;
        sum = sum + (textureSampleLevel(src, samp, uv + d, 0.0).rgb + textureSampleLevel(src, samp, uv - d, 0.0).rgb) * w;
        wsum = wsum + 2.0 * w;
    }
    return vec4<f32>(sum / wsum, 1.0);
}

@fragment
fn fs_blur_x(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return blur(pos.xy, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_blur_y(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return blur(pos.xy, vec2<f32>(0.0, 1.0));
}
