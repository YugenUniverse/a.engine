// G-buffer pass: lit color + normal/material for the ASCII pass.
// Shading matches ae_raster's CPU renderer (the reference).

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    ambient: vec4<f32>,   // rgb, w = directional light count (they come first)
    params: vec4<f32>,    // x = near, y = far, z = view width / height
    forward: vec4<f32>,   // camera forward (for view depth)
    light_vp: mat4x4<f32>,
    shadow: vec4<f32>,    // x = on, y = depth bias, z = normal offset (world), w = strength
    shadow2: vec4<f32>,   // x = shadowed light index, y = map size, z = edge fade
    fog: vec4<f32>,       // rgb, w = density
    fog2: vec4<f32>,      // x = start, y = on
    glyph: vec4<f32>,     // x = surface glyphs on (pixel output), y = hybrid frame (Object letters on), z = painted brightness, w = material hue (letters)
    time: vec4<f32>,      // x = time (s), y = wind count
    cluster: vec4<f32>,   // tiles x, tiles y, depth slices, slices per ln(depth / near)
    cluster2: vec4<f32>,  // x = near, y = guard band (NDC halves)
    field: vec4<f32>,     // ground field: xy = world xz of its corner, z = size, w = on
    field2: vec4<f32>,    // x = ground height, y = cells per side, z = swell per wind strength
    // Per wind, two rows: (direction xz, strength, gust scale) and
    // (speed, flutter, waves, wavelength).
    winds: array<vec4<f32>, 8>,
    rim: vec4<f32>,       // characters: rim light rgb, w = how much their body is darkened
};

struct LightG {
    a: vec4<f32>,   // xyz = direction (kind 0) or position (kind 1); w = kind
    b: vec4<f32>,   // rgb = color; w = range
};

struct Mat {
    color: vec4<f32>,     // rgb, w = specular
    emissive: vec4<f32>,  // rgb, w = shininess
    extra: vec4<f32>,     // x = unlit, y = style id, z = field light (1 ground, 2 grass), w = field surface (1 water, 2 soft)
    uv: vec4<f32>,        // xy = uv scale, z = alpha cutoff, w = soft ground depth
    glyph: vec4<f32>,     // surface glyphs: xy = cell size (world, box), z = jitter, w = gain
    glyph2: vec4<f32>,    // x = first layer, y = count, z = mapping (0 off, 1 box, 2 along UVs, 3 screen)
    glyph_uv: vec4<f32>,  // xy = glyph cells per UV unit (screen: glyph cell in pixels)
    ink: vec4<f32>,       // rgb glyph color multiplier, w = texture by world position
    paper: vec4<f32>,     // rgb background multiplier, w = paper lit per pixel
    surf: vec4<f32>,      // field surfaces: rgb = sky color reflected (water); w = 1: no fog
    splat: array<vec4<f32>, 4>, // terrain layers: rgb = color, w = first glyph layer
    splat_n: vec4<f32>,   // glyph count per layer (0 everywhere: no splat; 0.5: the material's set)
    splat_g: vec4<f32>,   // gain per layer
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> lights: array<LightG>;
@group(0) @binding(2) var<storage, read> mats: array<Mat>;
// Per cluster: (offset, count) into this same array, then light indices.
@group(0) @binding(3) var<storage, read> clusters: array<u32>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var shadow_tex: texture_depth_2d;
// Nearest + compare: one texel per tap, 1 when ref <= stored (GL can't textureLoad depth).
@group(2) @binding(1) var shadow_cmp: sampler_comparison;
// The ground field (see field.wgsl): bend state and point light per cell.
@group(2) @binding(2) var field_state: texture_2d<f32>;
@group(2) @binding(3) var field_light_grass: texture_2d<f32>;
@group(2) @binding(4) var field_light_ground: texture_2d<f32>;
@group(2) @binding(5) var field_samp: sampler;
@group(2) @binding(6) var field_soft: texture_2d<f32>;   // trample xy, dent z
@group(2) @binding(7) var field_water: texture_2d<f32>;  // height x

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
    // Four lookups half a texel apart, each comparing a 2×2 block and
    // blending by position (the sampler filters): a smooth 3×3 footprint
    // for less than half the lookups of nine nearest ones.
    let texel = 1.0 / g.shadow2.y;
    let uv = vec2<f32>((c.x + 1.0) * 0.5, (1.0 - c.y) * 0.5);
    let z = c.z - g.shadow.y;
    var lit = 0.0;
    lit = lit + textureSampleCompareLevel(shadow_tex, shadow_cmp, uv + vec2<f32>(-0.5, -0.5) * texel, z);
    lit = lit + textureSampleCompareLevel(shadow_tex, shadow_cmp, uv + vec2<f32>(0.5, -0.5) * texel, z);
    lit = lit + textureSampleCompareLevel(shadow_tex, shadow_cmp, uv + vec2<f32>(-0.5, 0.5) * texel, z);
    lit = lit + textureSampleCompareLevel(shadow_tex, shadow_cmp, uv + vec2<f32>(0.5, 0.5) * texel, z);
    // Fade out toward the map's edge (as ae_raster::Shadow::edge_fade).
    let e = max(abs(c.x), abs(c.y));
    var fade = 1.0;
    if (g.shadow2.z > 0.0) {
        fade = smoothstep(0.0, 1.0, clamp((1.0 - e) / g.shadow2.z, 0.0, 1.0));
    }
    return 1.0 - clamp(g.shadow.w, 0.0, 1.0) * fade * (1.0 - lit / 4.0);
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
    @location(12) letters: vec3<f32>,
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
    // Object letters: glyph height and the grid's anchor (pixels).
    @location(7) @interpolate(flat) letters: vec3<f32>,
};

@vertex
fn vs(v: VsIn) -> VsOut {
    let model = mat4x4<f32>(v.m0, v.m1, v.m2, v.m3);
    let nmat = mat3x3<f32>(v.n0.xyz, v.n1.xyz, v.n2.xyz);
    var world = model * vec4<f32>(v.pos, 1.0);
    var normal = nmat * v.normal;
    // Field surfaces (water, soft ground) rise and sink with the field.
    let m = mats[v.mat];
    if (m.extra.w > 0.5) {
        let f = field_surface(m, world.xyz);
        world.y = world.y + f.x;
        normal = vec3<f32>(-f.y, 1.0, -f.z);
    }
    var o: VsOut;
    o.clip = g.view_proj * world;
    o.world = world.xyz;
    o.normal = normal;
    // Terrain splatting reads the vertex color as layer weights.
    o.color = select(v.color * mats[v.mat].color.rgb, v.color, splat_on(mats[v.mat]));
    o.uv = v.uv * mats[v.mat].uv.xy;
    o.mat = v.mat;
    o.local = v.pos * vec3<f32>(length(v.m0.xyz), length(v.m1.xyz), length(v.m2.xyz));
    o.lnormal = v.normal;
    o.letters = v.letters;
    return o;
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

// Where a world point falls on the ground field (0..1), or -1 outside it
// or with no field.
fn field_uv(world: vec3<f32>) -> vec2<f32> {
    if (g.field.w < 0.5) {
        return vec2<f32>(-1.0);
    }
    let uv = (world.xz - g.field.xy) / g.field.z;
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return vec2<f32>(-1.0);
    }
    return uv;
}

// Swells each wind rolls along it (two trains per wind, the second
// turned and shorter, so the sea never looks ruled): height and slope
// (d/dx, d/dz).
fn swell(xz: vec2<f32>) -> vec3<f32> {
    var r = vec3<f32>(0.0);
    for (var k = 0u; k < u32(g.time.y); k = k + 1u) {
        let a = g.winds[2u * k];
        let amp = a.z * g.field2.z;
        if (amp <= 0.0) {
            continue;
        }
        let wn = 6.2831853 / max(g.winds[2u * k + 1u].w, 0.5);
        for (var j = 0u; j < 2u; j = j + 1u) {
            let fj = f32(j);
            let c = cos(0.7 * fj);
            let sn = sin(0.7 * fj);
            let dir = vec2<f32>(a.x * c - a.y * sn, a.x * sn + a.y * c);
            let kj = wn * (1.0 + 0.7 * fj);
            let aj = amp * (1.0 - 0.6 * fj);
            let ph = kj * dot(xz, dir) - sqrt(9.81 * kj) * g.time.x + f32(k) * 1.3 + fj * 2.1;
            r = r + vec3<f32>(aj * sin(ph), aj * kj * cos(ph) * dir);
        }
    }
    return r;
}

// A field layer channel and its slope at `uv` (central differences).
fn field_slope(tex_id: u32, uv: vec2<f32>) -> vec3<f32> {
    let e = 1.0 / max(g.field2.y, 1.0);
    let cell = g.field.z * e;
    var c = array<vec2<f32>, 5>(uv, uv + vec2<f32>(e, 0.0), uv - vec2<f32>(e, 0.0), uv + vec2<f32>(0.0, e), uv - vec2<f32>(0.0, e));
    var v = array<f32, 5>(0.0, 0.0, 0.0, 0.0, 0.0);
    for (var k = 0u; k < 5u; k = k + 1u) {
        if (tex_id == 0u) {
            v[k] = textureSampleLevel(field_water, field_samp, c[k], 0.0).x;
        } else {
            v[k] = textureSampleLevel(field_soft, field_samp, c[k], 0.0).z;
        }
    }
    return vec3<f32>(v[0], (v[1] - v[2]) / (2.0 * cell), (v[3] - v[4]) / (2.0 * cell));
}

// How a field surface (water, soft ground) moves at a world point: height
// offset and slope (d/dx, d/dz). Zero off the field.
fn field_surface(m: Mat, world: vec3<f32>) -> vec3<f32> {
    let uv = field_uv(world);
    if (m.extra.w < 0.5 || uv.x < 0.0) {
        return vec3<f32>(0.0);
    }
    if (m.extra.w < 1.5) {
        return field_slope(0u, uv) + swell(world.xz);
    }
    return -field_slope(1u, uv) * m.uv.w;
}

// The cluster a world point falls in (same as ClusterGrid::cluster_of).
fn cluster_index(world: vec3<f32>) -> u32 {
    let c = g.view_proj * vec4<f32>(world, 1.0);
    var w = c.w;
    if (abs(w) < 1e-6) {
        w = 1e-6;
    }
    let ndc = c.xy / w;
    let u = (ndc * 0.5 + 0.5 + g.cluster2.y) / (1.0 + 2.0 * g.cluster2.y);
    let tx = u32(clamp(floor(u.x * g.cluster.x), 0.0, g.cluster.x - 1.0));
    let ty = u32(clamp(floor(u.y * g.cluster.y), 0.0, g.cluster.y - 1.0));
    let depth = max(dot(world - g.eye.xyz, g.forward.xyz), g.cluster2.x);
    let tz = u32(clamp(floor(log(depth / g.cluster2.x) * g.cluster.w), 0.0, g.cluster.z - 1.0));
    return (tz * u32(g.cluster.y) + ty) * u32(g.cluster.x) + tx;
}

// Lit color of a surface point: same as the CPU renderer when `wrap` is 0.
// `wrap` > 0 lets light reach around the surface (thin, translucent things
// like grass: 1 = half of a light from the side still counts).
// Directional lights all apply; point lights come from the point's cluster.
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
    let shiny = m.color.w > 0.0;
    let view_dir = normalize(g.eye.xyz - world);
    let directional = u32(g.ambient.w);
    for (var k = 0u; k < directional; k = k + 1u) {
        let l = lights[k];
        var lc = l.b.rgb;
        if (k == u32(g.shadow2.x)) {
            lc = lc * vis;
        }
        let to_light = -normalize(l.a.xyz);
        let ndl = (dot(n, to_light) + wrap) / (1.0 + wrap);
        if (ndl > 0.0) {
            diffuse = diffuse + lc * ndl;
            if (shiny) {
                spec = spec + lc * pow(max(dot(n, normalize(to_light + view_dir)), 0.0), m.emissive.w);
            }
        }
    }
    // Field-lit surfaces (ground, grass) take their point light from the
    // ground field: one texel instead of the light loop.
    var first = 0u;
    var end = 0u;
    let fuv = field_uv(world);
    if (m.extra.z > 0.5 && fuv.x >= 0.0) {
        if (m.extra.z > 1.5) {
            diffuse = diffuse + textureSampleLevel(field_light_grass, field_samp, fuv, 0.0).rgb;
        } else {
            diffuse = diffuse + textureSampleLevel(field_light_ground, field_samp, fuv, 0.0).rgb;
        }
    } else {
        let ci = cluster_index(world);
        first = clusters[ci];
        end = clusters[ci + 1u];
    }
    for (var k = first; k < end; k = k + 1u) {
        let l = lights[clusters[k]];
        let d = l.a.xyz - world;
        let d2 = dot(d, d);
        let r = l.b.w;
        if (d2 >= r * r) {
            continue;
        }
        let inv = inverseSqrt(max(d2, 1e-12));
        let to_light = d * inv;
        let ndl = (dot(n, to_light) + wrap) / (1.0 + wrap);
        if (ndl <= 0.0) {
            continue;
        }
        let f = 1.0 - d2 * inv / r;
        let lc = l.b.rgb * (f * f);
        diffuse = diffuse + lc * ndl;
        if (shiny) {
            spec = spec + lc * pow(max(dot(n, normalize(to_light + view_dir)), 0.0), m.emissive.w);
        }
    }
    return base * diffuse + spec * m.color.w + m.emissive.rgb;
}

fn splat_on(m: Mat) -> bool {
    return dot(m.splat_n, vec4<f32>(1.0)) > 0.25;
}

// Terrain layer weights from a vertex color: rgb = layers 1..3, layer 0
// takes what's left.
fn splat_weights(c: vec3<f32>) -> vec4<f32> {
    let w = max(c, vec3<f32>(0.0));
    return vec4<f32>(max(1.0 - w.x - w.y - w.z, 0.0), w);
}

fn splat_blend(m: Mat, w: vec4<f32>) -> vec3<f32> {
    let c = m.splat[0].rgb * w.x + m.splat[1].rgb * w.y + m.splat[2].rgb * w.z + m.splat[3].rgb * w.w;
    return c / max(dot(w, vec4<f32>(1.0)), 1e-4);
}

// One layer by its weight: `r` (0..1, the same for a whole glyph cell)
// falls in one layer's share.
fn splat_pick(w: vec4<f32>, r: f32) -> u32 {
    let total = max(dot(w, vec4<f32>(1.0)), 1e-4);
    var acc = 0.0;
    for (var k = 0u; k < 3u; k = k + 1u) {
        acc = acc + w[k] / total;
        if (r < acc) {
            return k;
        }
    }
    return 3u;
}

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Where a pixel sits in its surface's glyph grid (in glyph cells).
fn glyph_coords(i: VsOut, ln: vec3<f32>, wn: vec3<f32>, m: Mat) -> vec2<f32> {
    if (m.glyph2.z > 3.5) {
        let h = max(i.letters.x, 1.0);
        return (i.clip.xy - i.letters.yz) / vec2<f32>(h * m.glyph_uv.x, h);
    }
    if (m.glyph2.z > 2.5) {
        return i.clip.xy / max(m.glyph_uv.xy, vec2<f32>(1e-3));
    }
    if (m.glyph2.z > 1.5) {
        return i.uv * m.glyph_uv.xy;
    }
    let cell = max(m.glyph.xy, vec2<f32>(1e-6));
    // Box: project along the dominant object axis; walls stay upright,
    // and each face reads left to right seen from outside. World: the
    // same from world position and normal (glyph_uv.z set).
    let world = m.glyph_uv.z > 0.5;
    let dn = select(ln, wn, world);
    let a = abs(dn);
    let p = select(i.local, i.world, world);
    var q: vec2<f32>;
    if (a.x >= a.y && a.x >= a.z) {
        q = vec2<f32>(-p.z * sign(dn.x), -p.y);
    } else if (a.z >= a.y) {
        q = vec2<f32>(p.x * sign(dn.z), -p.y);
    } else {
        q = vec2<f32>(p.x, p.z * sign(dn.y));
    }
    return q / cell;
}

// Texture coordinates: the mesh's, or (ink.w set) from world position,
// projected along the surface's main axis (`uv.xy` repeats per meter;
// walls stay upright).
fn surface_uv(i: VsOut, m: Mat) -> vec2<f32> {
    let n = abs(i.normal);
    let p = i.world;
    var q: vec2<f32>;
    if (n.x >= n.y && n.x >= n.z) {
        q = vec2<f32>(p.z, -p.y);
    } else if (n.z >= n.y) {
        q = vec2<f32>(p.x, -p.y);
    } else {
        q = p.xz;
    }
    return select(i.uv, q * m.uv.xy, m.ink.w > 0.5);
}

// Off in the plain variant of the scene pipelines (`MaterialRaw::rich`):
// materials with no terrain splat, field surface (water, ripples), smooth
// paper or character rim get a shader without them, which runs more
// pixels at once (a smaller shader on Intel: ~10% on the meadow's ground).
override RICH: bool = true;

@fragment
fn fs(i: VsOut, @builtin(front_facing) front: bool) -> FsOut {
    let m = mats[i.mat];
    let t = textureSample(tex, samp, surface_uv(i, m));
    var n = normalize(i.normal);
    // Field surfaces: the slope per pixel (ripples finer than the mesh).
    if (RICH && m.extra.w > 0.5 && field_uv(i.world).x >= 0.0) {
        let f = field_surface(m, i.world);
        n = normalize(vec3<f32>(-f.y, 1.0, -f.z));
    }
    var ln = i.lnormal;
    if (!front) {
        n = -n;
        ln = -ln;
    }
    // Derivatives first, while every pixel of the quad still runs.
    let gp = glyph_coords(i, ln, n, m);
    let gx = dpdx(gp);
    let gy = dpdy(gp);
    let wx = dpdx(i.world);
    let wy = dpdy(i.world);
    let ux = dpdx(i.uv);
    let uy = dpdy(i.uv);
    let nx = dpdx(n);
    let ny = dpdy(n);
    let cx = dpdx(i.color);
    let cy = dpdy(i.color);
    let splat = RICH && splat_on(m);
    if (t.a < m.uv.z) {
        discard;
    }
    // Up to two points get lit: the pixel itself, and for surface glyphs
    // the glyph cell's center. `shade` has one call site (in a loop) so the
    // light loops are compiled once: a smaller shader runs more pixels at a
    // time, which matters more than anything else with many lights.
    let glyphs = (g.glyph.x > 0.5 || (g.glyph.y > 0.5 && m.glyph2.w > 0.5)) && m.glyph2.z > 0.5;
    var pixel_base = i.color * t.rgb;
    if (splat) {
        // Between glyphs the layers blend smoothly.
        pixel_base = splat_blend(m, splat_weights(i.color)) * m.color.rgb * t.rgb;
    }
    // The glyph set and gain (a terrain layer's, with splat).
    var g_first = m.glyph2.x;
    var g_count = m.glyph2.y;
    var g_gain = m.glyph.w;
    var cell = vec2<f32>(0.0);
    var wc = i.world;
    var nc = n;
    var base_c = pixel_base;
    var paper_on = false;
    if (glyphs) {
        // Light the glyph cell at its center: step from this pixel to the
        // center in screen space (inverting the glyph-space derivatives),
        // then move the world position and UV by the same step.
        cell = floor(gp);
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
        wc = i.world + wx * s.x + wy * s.y;
        let uc = i.uv + ux * s.x + uy * s.y;
        nc = normalize(n + nx * s.x + ny * s.y);
        let tc = textureSampleGrad(tex, samp, uc, ux, uy).rgb;
        base_c = i.color * tc;
        if (splat) {
            // One layer per glyph cell, by the weights at its center.
            let wc_w = splat_weights(i.color + cx * s.x + cy * s.y);
            let k = splat_pick(wc_w, hash2(cell + vec2<f32>(17.3, 5.9)));
            base_c = m.splat[k].rgb * m.color.rgb * tc;
            if (m.splat_n[k] > 0.75) {
                g_first = m.splat[k].w;
                g_count = m.splat_n[k];
            }
            g_gain = m.splat_g[k];
        }
        // Smooth paper: the paper between glyphs is lit per pixel, so it
        // shades with no steps at cell borders (a second lighting). Else it
        // takes the cell's light, below.
        paper_on = RICH && m.paper.w > 0.5 && any(m.paper.rgb > vec3<f32>(0.0));
    }
    var lit = vec3<f32>(0.0);
    var paper = vec3<f32>(0.0);
    let points = select(1u, 2u, paper_on);
    for (var q = 0u; q < points; q = q + 1u) {
        let second = q == 1u;
        let pw = select(wc, i.world, second);
        let pn = select(nc, n, second);
        var c = shade(pw, pn, select(base_c, pixel_base, second), m, 0.0);
        // Water mirrors the sky, more at grazing angles (Schlick's Fresnel):
        // every ripple tilts the normal and changes the light.
        if (RICH && m.extra.w > 0.5 && m.extra.w < 1.5) {
            let v = normalize(g.eye.xyz - pw);
            let fr = 0.02 + 0.98 * pow(1.0 - clamp(dot(pn, v), 0.0, 1.0), 5.0);
            c = c + m.surf.rgb * fr;
        }
        if (second) {
            paper = c;
        } else {
            lit = c;
        }
    }
    var color = lit;
    // Letters keep the material's own hue under colored light (at the lit
    // brightness): not on painted or unlit surfaces.
    if (g.glyph.w > 0.0 && m.glyph_uv.w < 0.5 && m.extra.x < 0.5) {
        // (The letters converter's weights: the same brightness, the same
        // letters.)
        let lum = vec3<f32>(0.2126, 0.7152, 0.0722);
        let la = dot(base_c, lum);
        if (la > 1e-4) {
            color = mix(color, base_c * (dot(color, lum) / la), g.glyph.w);
        }
    }
    // A character: darker toward its middle, a rim of light at its edges.
    if (RICH && m.extra.y > 0.5) {
        let v = normalize(g.eye.xyz - i.world);
        let facing = clamp(dot(n, v), 0.0, 1.0);
        let edge = pow(1.0 - facing, 2.5);
        // (The rim tinted by the material's own hue, so it brightens the
        // edge without washing a red coat or an orange fox to blue-grey.)
        let hue = base_c / max(max(base_c.r, max(base_c.g, base_c.b)), 1e-3);
        let rim = g.rim.rgb * mix(vec3<f32>(1.0), hue, 0.6);
        color = color * (1.0 - g.rim.w * facing) + rim * edge;
    }
    if (glyphs) {
        // Brightness picks the glyph (sparse to dense), jitter varies it.
        // Glyphs take the cell's light (one color per glyph).
        let count = max(g_count, 1.0);
        let b = clamp(dot(lit, vec3<f32>(0.299, 0.587, 0.114)) * g_gain, 0.0, 1.0);
        let pick = b * (count - 1.0) + (hash2(cell) - 0.5) * m.glyph.z;
        let idx = i32(g_first + clamp(round(pick), 0.0, count - 1.0));
        let cov = textureSampleGrad(glyph_tex, glyph_samp, fract(gp), idx, gx, gy).r;
        if (!paper_on) {
            // The cell's light, with the pixel's own texture color (the
            // texture keeps its detail under the glyphs).
            paper = lit * clamp(pixel_base / max(base_c, vec3<f32>(1e-3)), vec3<f32>(0.0), vec3<f32>(4.0));
        }
        color = mix(paper * m.paper.rgb, lit * m.ink.rgb, cov);
    }
    if (g.fog2.y > 0.5 && m.surf.w < 0.5) {
        let d = length(i.world - g.eye.xyz);
        let f = 1.0 - exp(-max(d - g.fog2.x, 0.0) * max(g.fog.w, 0.0));
        color = mix(color, g.fog.rgb, f);
    }
    var o: FsOut;
    // Alpha carries the view depth (0 = nothing drawn); GL can't copy depth buffers.
    // Painted surfaces in a hybrid frame: dimmed under the strokes (1),
    // or at full light (2: ASCII art, signs).
    let painted = select(1.0, g.glyph.z, m.glyph_uv.w > 0.5 && m.glyph_uv.w < 1.5);
    o.color = vec4<f32>(color * painted, max(dot(i.world - g.eye.xyz, g.forward.xyz), 1e-4));
    o.normal = vec4<f32>(n, m.extra.y);
    return o;
}

// The occluder twin (a hybrid frame's letters pass): no color, the view
// depth negated (the ASCII pass counts it for outlines, not as letters).
@fragment
fn fs_occluder(i: VsOut) -> FsOut {
    // Cut out like the full shader: the transparent parts of ASCII art,
    // leaves and grass cards hide nothing.
    let m = mats[i.mat];
    if (textureSample(tex, samp, surface_uv(i, m)).a < m.uv.z) {
        discard;
    }
    var o: FsOut;
    var depth = max(dot(i.world - g.eye.xyz, g.forward.xyz), 1e-4);
    // Painted at full light (ASCII art): marked by a huge depth, so the
    // ASCII pass neither outlines around it nor drops what shows through
    // its gaps (ART_OCCLUDER there).
    if (m.glyph_uv.w > 1.5) {
        depth = depth + 1e9;
    }
    o.color = vec4<f32>(0.0, 0.0, 0.0, -depth);
    o.normal = vec4<f32>(0.0);
    return o;
}
