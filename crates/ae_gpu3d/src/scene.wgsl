// G-buffer pass: lit color + normal/material for the ASCII pass.
// Shading matches ae_raster's CPU renderer (the reference).

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    ambient: vec4<f32>,   // rgb, w = light count
    params: vec4<f32>,
    forward: vec4<f32>,   // camera forward (for view depth)
    light_vp: mat4x4<f32>,
    shadow: vec4<f32>,    // x = on, y = depth bias, z = normal offset (world), w = strength
    shadow2: vec4<f32>,   // x = shadowed light index, y = map size
    fog: vec4<f32>,       // rgb, w = density
    fog2: vec4<f32>,      // x = start, y = on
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
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> lights: array<LightG>;
@group(0) @binding(2) var<storage, read> mats: array<Mat>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var shadow_tex: texture_depth_2d;
// Nearest + compare: one texel per tap, 1 when ref <= stored (GL can't textureLoad depth).
@group(2) @binding(1) var shadow_cmp: sampler_comparison;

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
    return o;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

@fragment
fn fs(i: VsOut, @builtin(front_facing) front: bool) -> FsOut {
    let m = mats[i.mat];
    let t = textureSample(tex, samp, i.uv);
    if (t.a < m.uv.z) {
        discard;
    }
    let base = i.color * t.rgb;
    var n = normalize(i.normal);
    if (!front) {
        n = -n;
    }
    var color: vec3<f32>;
    if (m.extra.x > 0.5) {
        color = base + m.emissive.rgb;
    } else {
        var vis = 1.0;
        if (g.shadow.x > 0.5) {
            vis = shadow_visibility(i.world, n);
        }
        var diffuse = g.ambient.rgb;
        var spec = vec3<f32>(0.0);
        let view_dir = normalize(g.eye.xyz - i.world);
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
                let d = l.a.xyz - i.world;
                let dist = length(d);
                let f = max(1.0 - dist / max(l.b.w, 1e-4), 0.0);
                to_light = d / max(dist, 1e-6);
                lc = lc * f * f;
            }
            let ndl = dot(n, to_light);
            if (ndl <= 0.0) {
                continue;
            }
            diffuse = diffuse + lc * ndl;
            if (m.color.w > 0.0) {
                let h = normalize(to_light + view_dir);
                spec = spec + lc * m.color.w * pow(max(dot(n, h), 0.0), m.emissive.w);
            }
        }
        color = base * diffuse + spec + m.emissive.rgb;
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
