// Pass 2: scale the offscreen grid image into the window (letterboxed),
// with optional CRT-style effects.

struct Post {
    fx: vec4<f32>,    // x = scanlines, y = curvature, z = vignette, w = time
    src: vec4<f32>,   // xy = source size in pixels, z = 1 if the target is sRGB, w = fade
};

@group(0) @binding(0) var<uniform> p: Post;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var backdrop: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VOut {
    // One triangle that covers the viewport.
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var out: VOut;
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    var uv = in.uv;
    let curvature = p.fx.y;
    if (curvature > 0.0) {
        var c = uv * 2.0 - 1.0;
        c = c * (1.0 + curvature * 0.25 * vec2<f32>(c.y * c.y, c.x * c.x));
        uv = c * 0.5 + 0.5;
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
    }
    let cells = textureSampleLevel(src, samp, uv, 0.0);
    let back = textureSampleLevel(backdrop, samp, uv, 0.0).rgb;
    var color = cells.rgb + back * (1.0 - cells.a);

    let scan = p.fx.x;
    if (scan > 0.0) {
        let s = 0.5 + 0.5 * cos(uv.y * p.src.y * 6.2831853);
        color = color * mix(1.0, 0.55 + 0.45 * s, scan);
    }
    let vig = p.fx.z;
    if (vig > 0.0) {
        let d = uv - 0.5;
        color = color * mix(1.0, clamp(1.0 - dot(d, d) * 2.2, 0.0, 1.0), vig);
    }
    color = color * (1.0 - p.src.w);
    if (p.src.z > 0.5) {
        color = to_linear(color);
    }
    return vec4<f32>(color, 1.0);
}
