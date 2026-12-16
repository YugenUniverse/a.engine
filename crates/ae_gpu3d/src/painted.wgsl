// Painted surfaces at a lower resolution (`Gpu3D::painted_scale`), for
// hybrid frames: the ground under the grass strokes is shaded on a smaller
// target, then pasted under the strokes at full size.

// The start of the scene's globals (same layout).
struct View {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    ambient: vec4<f32>,
    params: vec4<f32>,
    forward: vec4<f32>,
};

struct Params {
    // xy: full-size pixels per small pixel; zw: the small target's size.
    ratio: vec4<f32>,
};

@group(0) @binding(0) var<uniform> v: View;
@group(0) @binding(1) var<uniform> prm: Params;
// Depth: the full G-buffer color (alpha: view depth, > 0 for solids).
// Paste: the small painted picture.
@group(0) @binding(2) var src: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

struct DepthOut {
    @builtin(frag_depth) depth: f32,
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

// The solids' depth at the small size, so they hide the painted surfaces
// behind them (nothing shows through the letters). Painted surfaces wrote
// their depth negated in the letters pass: they don't hide each other here.
@fragment
fn fs_depth(@builtin(position) pos: vec4<f32>) -> DepthOut {
    let size = vec2<i32>(textureDimensions(src));
    let p = min(vec2<i32>(floor(pos.xy * prm.ratio.xy)), size - 1);
    let d = textureLoad(src, p, 0).a;
    var o: DepthOut;
    o.color = vec4<f32>(0.0);
    o.normal = vec4<f32>(0.0);
    o.depth = 1.0;
    if (d > 0.0) {
        let c = v.view_proj * vec4<f32>(v.eye.xyz + v.forward.xyz * d, 1.0);
        o.depth = clamp(c.z / c.w, 0.0, 1.0);
    }
    return o;
}

struct PasteOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

// The small picture at full size: bilinear between the small pixels that
// hold a painted surface (empty ones don't darken the edges); the view
// depth from the nearest, so a pixel is painted or not as the small one.
@fragment
fn fs_paste(@builtin(position) pos: vec4<f32>) -> PasteOut {
    let size = vec2<i32>(prm.ratio.zw);
    let at = pos.xy / prm.ratio.xy - 0.5;
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    let near = textureLoad(src, clamp(vec2<i32>(round(at)), vec2<i32>(0), size - 1), 0);
    if (near.a <= 0.0) {
        discard;
    }
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k = k + 1) {
        let o = vec2<i32>(k & 1, k >> 1u);
        let t = textureLoad(src, clamp(base + o, vec2<i32>(0), size - 1), 0);
        let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if (t.a > 0.0) {
            sum = sum + t.rgb * w;
            total = total + w;
        }
    }
    var out: PasteOut;
    out.color = vec4<f32>(sum / max(total, 1e-6), near.a);
    out.normal = vec4<f32>(0.0);
    return out;
}
