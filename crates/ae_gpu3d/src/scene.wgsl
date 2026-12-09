// G-buffer pass: lit color + normal/material for the ASCII pass.
// Shading matches ae_raster's CPU renderer (the reference).

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    ambient: vec4<f32>,   // rgb, w = light count
    params: vec4<f32>,    // x = near, y = far, z = view width / height
    forward: vec4<f32>,   // camera forward (for view depth)
    light_vp: mat4x4<f32>,
    shadow: vec4<f32>,    // x = on, y = depth bias, z = normal offset (world), w = strength
    shadow2: vec4<f32>,   // x = shadowed light index, y = map size
    fog: vec4<f32>,       // rgb, w = density
    fog2: vec4<f32>,      // x = start, y = on
    glyph: vec4<f32>,     // x = surface glyphs on (pixel output)
    wind: vec4<f32>,      // xy = direction (world xz), z = strength, w = gust scale
    wind2: vec4<f32>,     // x = gust speed, y = time, z = flutter
};

struct LightG {
    a: vec4<f32>,   // xyz = direction (kind 0) or position (kind 1); w = kind
    b: vec4<f32>,   // rgb = color; w = range
};

struct Mat {
    color: vec4<f32>,     // rgb, w = specular
    emissive: vec4<f32>,  // rgb, w = shininess
    extra: vec4<f32>,     // x = unlit, y = style id
    uv: vec4<f32>,        // xy = uv scale, z = alpha cutoff
    glyph: vec4<f32>,     // surface glyphs: xy = cell size (world, box), z = jitter, w = gain
    glyph2: vec4<f32>,    // x = first layer, y = count, z = mapping (0 off, 1 box, 2 along UVs)
    glyph_uv: vec4<f32>,  // xy = glyph cells per UV unit
    ink: vec4<f32>,       // rgb glyph color multiplier
    paper: vec4<f32>,     // rgb background multiplier
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> lights: array<LightG>;
@group(0) @binding(2) var<storage, read> mats: array<Mat>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var shadow_tex: texture_depth_2d;
// Nearest + compare: one texel per tap, 1 when ref <= stored (GL can't textureLoad depth).
@group(2) @binding(1) var shadow_cmp: sampler_comparison;
// Surface glyph bitmaps: one layer per glyph, mipmapped.
@group(3) @binding(0) var glyph_tex: texture_2d_array<f32>;
@group(3) @binding(1) var glyph_samp: sampler;

// Same as ae_raster::ShadowMap::visibility: 3×3 percentage-closer filter.
fn shadow_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = world + n * g.shadow.z;
    let c = g.light_vp * vec4<f32>(p, 1.0);
    if (abs(c.x) > 1.0 || abs(c.y) > 1.0 || c.z < 0.0 || c.z > 1.0) {
        return 1.0;
    }
    let size = i32(g.shadow2.y);
    let tx = i32(floor((c.x + 1.0) * 0.5 * f32(size)));
    let ty = i32(floor((1.0 - c.y) * 0.5 * f32(size)));
    var lit = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let q = vec2<i32>(clamp(tx + dx, 0, size - 1), clamp(ty + dy, 0, size - 1));
            let uv = (vec2<f32>(q) + 0.5) / f32(size);
            lit = lit + textureSampleCompareLevel(shadow_tex, shadow_cmp, uv, c.z - g.shadow.y);
        }
    }
    return 1.0 - clamp(g.shadow.w, 0.0, 1.0) * (1.0 - lit / 9.0);
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) mat: u32,
};

@vertex
fn vs_shadow(v: VsIn) -> ShadowOut {
    let model = mat4x4<f32>(v.m0, v.m1, v.m2, v.m3);
    var o: ShadowOut;
    o.clip = g.light_vp * (model * vec4<f32>(v.pos, 1.0));
    o.uv = v.uv * mats[v.mat].uv.xy;
    o.mat = v.mat;
    return o;
}

@fragment
fn fs_shadow(i: ShadowOut) {
    let t = textureSample(tex, samp, i.uv);
    if (t.a < mats[i.mat].uv.z) {
        discard;
    }
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) m0: vec4<f32>,
    @location(5) m1: vec4<f32>,
    @location(6) m2: vec4<f32>,
    @location(7) m3: vec4<f32>,
    @location(8) n0: vec4<f32>,
    @location(9) n1: vec4<f32>,
    @location(10) n2: vec4<f32>,
    @location(11) mat: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) @interpolate(flat) mat: u32,
    // Object-space position (times the object's scale) and normal, for
    // surface glyphs anchored to the object.
    @location(5) local: vec3<f32>,
    @location(6) lnormal: vec3<f32>,
};

@vertex
fn vs(v: VsIn) -> VsOut {
    let model = mat4x4<f32>(v.m0, v.m1, v.m2, v.m3);
    let nmat = mat3x3<f32>(v.n0.xyz, v.n1.xyz, v.n2.xyz);
    let world = model * vec4<f32>(v.pos, 1.0);
    var o: VsOut;
    o.clip = g.view_proj * world;
    o.world = world.xyz;
    o.normal = nmat * v.normal;
    o.color = v.color * mats[v.mat].color.rgb;
    o.uv = v.uv * mats[v.mat].uv.xy;
    o.mat = v.mat;
    o.local = v.pos * vec3<f32>(length(v.m0.xyz), length(v.m1.xyz), length(v.m2.xyz));
    o.lnormal = v.normal;
    return o;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

// Lit color of a surface point: same as the CPU renderer when `wrap` is 0.
// `wrap` > 0 lets light reach around the surface (thin, translucent things
// like grass: 1 = half of a light from the side still counts).
fn shade(world: vec3<f32>, n: vec3<f32>, base: vec3<f32>, m: Mat, wrap: f32) -> vec3<f32> {
    if (m.extra.x > 0.5) {
        return base + m.emissive.rgb;
    }
    var vis = 1.0;
    if (g.shadow.x > 0.5) {
        vis = shadow_visibility(world, n);
    }
    var diffuse = g.ambient.rgb;
    var spec = vec3<f32>(0.0);
    let view_dir = normalize(g.eye.xyz - world);
    let count = u32(g.ambient.w);
    for (var k = 0u; k < count; k = k + 1u) {
        let l = lights[k];
        var to_light: vec3<f32>;
        var lc = l.b.rgb;
        if (l.a.w < 0.5) {
            to_light = -normalize(l.a.xyz);
            if (k == u32(g.shadow2.x)) {
                lc = lc * vis;
            }
        } else {
            let d = l.a.xyz - world;
            let dist = length(d);
            let f = max(1.0 - dist / max(l.b.w, 1e-4), 0.0);
            to_light = d / max(dist, 1e-6);
            lc = lc * f * f;
        }
        let ndl = (dot(n, to_light) + wrap) / (1.0 + wrap);
        if (ndl <= 0.0) {
            continue;
        }
        diffuse = diffuse + lc * ndl;
        if (m.color.w > 0.0) {
            let h = normalize(to_light + view_dir);
            spec = spec + lc * m.color.w * pow(max(dot(n, h), 0.0), m.emissive.w);
        }
    }
    return base * diffuse + spec + m.emissive.rgb;
}

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Where a pixel sits in its surface's glyph grid (in glyph cells).
fn glyph_coords(i: VsOut, ln: vec3<f32>, m: Mat) -> vec2<f32> {
    if (m.glyph2.z > 1.5) {
        return i.uv * m.glyph_uv.xy;
    }
    let cell = max(m.glyph.xy, vec2<f32>(1e-6));
    // Box: project along the dominant object axis; walls stay upright,
    // and each face reads left to right seen from outside.
    let a = abs(ln);
    let p = i.local;
    var q: vec2<f32>;
    if (a.x >= a.y && a.x >= a.z) {
        q = vec2<f32>(-p.z * sign(ln.x), -p.y);
    } else if (a.z >= a.y) {
        q = vec2<f32>(p.x * sign(ln.z), -p.y);
    } else {
        q = vec2<f32>(p.x, p.z * sign(ln.y));
    }
    return q / cell;
}

@fragment
fn fs(i: VsOut, @builtin(front_facing) front: bool) -> FsOut {
    let m = mats[i.mat];
    let t = textureSample(tex, samp, i.uv);
    var n = normalize(i.normal);
    var ln = i.lnormal;
    if (!front) {
        n = -n;
        ln = -ln;
    }
    // Derivatives first, while every pixel of the quad still runs.
    let gp = glyph_coords(i, ln, m);
    let gx = dpdx(gp);
    let gy = dpdy(gp);
    let wx = dpdx(i.world);
    let wy = dpdy(i.world);
    let ux = dpdx(i.uv);
    let uy = dpdy(i.uv);
    let nx = dpdx(n);
    let ny = dpdy(n);
    if (t.a < m.uv.z) {
        discard;
    }
    var color: vec3<f32>;
    if (g.glyph.x > 0.5 && m.glyph2.z > 0.5) {
        // Light the glyph cell at its center: step from this pixel to the
        // center in screen space (inverting the glyph-space derivatives),
        // then move the world position and UV by the same step.
        let cell = floor(gp);
        let d = cell + 0.5 - gp;
        let det = gx.x * gy.y - gy.x * gx.y;
        var s = vec2<f32>(0.0);
        if (abs(det) > 1e-12) {
            s = vec2<f32>(d.x * gy.y - gy.x * d.y, gx.x * d.y - d.x * gx.y) / det;
        }
        let sl = length(s);
        if (sl > 256.0) {
            s = s * (256.0 / sl);
        }
        // Everything the light depends on moves to the center, the normal
        // too: on curved surfaces every pixel of a cell then sees the same
        // light and picks the same glyph (no glyph split down the middle).
        let wc = i.world + wx * s.x + wy * s.y;
        let uc = i.uv + ux * s.x + uy * s.y;
        let nc = normalize(n + nx * s.x + ny * s.y);
        let base = i.color * textureSampleGrad(tex, samp, uc, ux, uy).rgb;
        let lit = shade(wc, nc, base, m, 0.0);
        // Brightness picks the glyph (sparse to dense), jitter varies it.
        let count = max(m.glyph2.y, 1.0);
        let b = clamp(dot(lit, vec3<f32>(0.299, 0.587, 0.114)) * m.glyph.w, 0.0, 1.0);
        let pick = b * (count - 1.0) + (hash2(cell) - 0.5) * m.glyph.z;
        let idx = i32(m.glyph2.x + clamp(round(pick), 0.0, count - 1.0));
        let cov = textureSampleGrad(glyph_tex, glyph_samp, fract(gp), idx, gx, gy).r;
        // Glyphs take the cell's light (one color per glyph); the paper
        // between them is lit per pixel, so it shades smoothly with no
        // steps at cell borders.
        var paper = vec3<f32>(0.0);
        if (any(m.paper.rgb > vec3<f32>(0.0))) {
            paper = shade(i.world, n, i.color * t.rgb, m, 0.0) * m.paper.rgb;
        }
        color = mix(paper, lit * m.ink.rgb, cov);
    } else {
        color = shade(i.world, n, i.color * t.rgb, m, 0.0);
    }
    if (g.fog2.y > 0.5) {
        let d = length(i.world - g.eye.xyz);
        let f = 1.0 - exp(-max(d - g.fog2.x, 0.0) * max(g.fog.w, 0.0));
        color = mix(color, g.fog.rgb, f);
    }
    var o: FsOut;
    // Alpha carries the view depth (0 = nothing drawn); GL can't copy depth buffers.
    o.color = vec4<f32>(color, max(dot(i.world - g.eye.xyz, g.forward.xyz), 1e-4));
    o.normal = vec4<f32>(n, m.extra.y);
    return o;
}
