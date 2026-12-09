// Glyph sprites: one glyph per instanced quad standing in the world
// (grass blades, flowers, fireflies, embers). Appended to scene.wgsl, so
// it shares the globals, lights, shading, shadows, fog and glyph array.

struct SpriteStyle {
    a: vec4<f32>,   // x = first layer, y = count, z = glyph width / height, w = lean steps (0/1 = none)
    b: vec4<f32>,   // x = facing (0 upright, 1 camera), y = wind amount, z = alpha cutoff, w = unlit
    c: vec4<f32>,   // rgb = emissive, w = style id (normal alpha, for the ASCII pass)
    d: vec4<f32>,   // rgb = tint, w = lean sensitivity
    e: vec4<f32>,   // x = root brightness (gradient; 1 = flat), y/z = fade near/far, w = 1 fade on + 2 no fog
    f: vec4<f32>,   // x = first input sprite, y = count, z = first light slot (the lighting pass), w = ground field on
    l: vec4<f32>,   // density LOD: x = full-density distance, y = far, z = most widening, w = on
};

@group(1) @binding(2) var<uniform> st: SpriteStyle;
// The lighting pass (compute) reads the sprites as raw words (SpriteRaw:
// pos 3, size, color 3, phase, glyph) and writes one light per sprite.
@group(1) @binding(3) var<storage, read> sprite_in: array<u32>;
@group(1) @binding(4) var<storage, read_write> sprite_lit: array<vec4<f32>>;
const SPRITE_WORDS: u32 = 9u;

struct SpriteIn {
    @location(0) pos: vec3<f32>,
    @location(1) size: f32,
    @location(2) color: vec3<f32>,
    @location(3) phase: f32,
    @location(4) glyph: u32,
    // Lit color from the lighting pass (before fog).
    @location(5) lit: vec4<f32>,
};

struct SpriteOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec3<f32>,
    @location(3) @interpolate(flat) layer: i32,
    @location(4) @interpolate(flat) normal: vec3<f32>,
};

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Horizontal push of the wind at a point, per unit of height (same as
// `Wind::at` on the CPU): gusts travel along the wind, plus a flutter.
fn wind_at(p: vec3<f32>, phase: f32) -> vec3<f32> {
    return gust_at(p) + flutter_at(phase);
}

// How hard wind `k` blows at a point, 0..1 (same as `Wind::gust`):
// drifting gust patches mixed with rolling crests.
fn wind_gust(k: u32, xz: vec2<f32>) -> f32 {
    let a = g.winds[2u * k];
    let b = g.winds[2u * k + 1u];
    let t = g.time.x;
    // Everything rides along with the wind.
    let moving = xz - a.xy * t * b.x;
    let noise = value_noise(moving * a.w);
    if (b.z <= 0.0) {
        return noise;
    }
    let warp = value_noise(moving * 0.13 + vec2<f32>(17.0)) * 3.0;
    let phase = dot(moving, a.xy) / max(b.w, 1e-3) * 6.2831853 + warp;
    let crest = 0.5 + 0.5 * sin(phase);
    let rolling = crest * crest * (0.6 + 0.4 * noise);
    return mix(noise, rolling, clamp(b.z, 0.0, 1.0));
}

// The traveling gusts of all winds (what the ground field follows).
fn gust_at(p: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < u32(g.time.y); k = k + 1u) {
        let a = g.winds[2u * k];
        sum = sum + vec3<f32>(a.x, 0.0, a.y) * a.z * (0.25 + 0.75 * wind_gust(k, p.xz));
    }
    return sum;
}

// Each blade's own flutter.
fn flutter_at(phase: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let w = sin(g.time.x * 2.7 + phase * 6.2831853);
    for (var k = 0u; k < u32(g.time.y); k = k + 1u) {
        let a = g.winds[2u * k];
        sum = sum + vec3<f32>(a.x, 0.0, a.y) * a.z * w * g.winds[2u * k + 1u].y;
    }
    return sum;
}

// The share of sprites kept at this distance (1 = all).
fn sprite_keep(pos: vec3<f32>) -> f32 {
    let d = distance(pos, g.eye.xyz);
    if (st.l.w > 0.5) {
        // Density LOD (same as `SpriteLod::keep`): full near, then falling
        // with the square of the distance (as many blades per pixel at
        // any distance), easing out to none at the far end.
        let near = st.l.x;
        let share = min(1.0, (near * near) / max(d * d, 1e-6));
        return share * clamp((st.l.y - d) / (st.l.y * 0.15), 0.0, 1.0);
    }
    if ((u32(st.e.w) & 1u) == 0u) {
        return 1.0;
    }
    return clamp((st.e.z - d) / (st.e.z - st.e.y), 0.0, 1.0);
}

// Distance thinning: a stable per-sprite random number (`sprite_rank`)
// against the share kept at this distance.
fn sprite_dropped(pos: vec3<f32>) -> bool {
    return sprite_rank(pos) >= sprite_keep(pos);
}

// Same as `sprite_rank` on the CPU, bit for bit: integer hashing of the
// position's exact bits (a float hash rounds differently on the GPU).
fn sprite_rank(pos: vec3<f32>) -> f32 {
    var h = (bitcast<u32>(pos.x) * 0x9E3779B1u) ^ (bitcast<u32>(pos.z) * 0x85EBCA77u);
    h = (h ^ (h >> 16u)) * 0x7FEB352Du;
    h = (h ^ (h >> 15u)) * 0x846CA68Bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777216.0;
}

// Kept sprites widen as their neighbours drop, so a thinned field still
// covers the ground (capped).
fn sprite_widen(pos: vec3<f32>) -> f32 {
    if (st.l.w < 0.5) {
        return 1.0;
    }
    return clamp(inverseSqrt(max(sprite_keep(pos), 1e-4)), 1.0, st.l.z);
}

struct SpriteFrame {
    right: vec3<f32>,
    up: vec3<f32>,
    normal: vec3<f32>,
    top: vec3<f32>,
};

// Orientation of a sprite and its (wind-bent) top.
fn sprite_frame(pos: vec3<f32>, size: f32, phase: f32) -> SpriteFrame {
    var f: SpriteFrame;
    if (st.b.x < 0.5) {
        // Upright: turn around Y to face the camera; lit from above.
        let to_eye = g.eye.xyz - pos;
        var h = vec3<f32>(to_eye.x, 0.0, to_eye.z);
        if (dot(h, h) < 1e-8) {
            h = -vec3<f32>(g.forward.x, 0.0, g.forward.z + 1e-4);
        }
        f.right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), normalize(h)));
        f.up = vec3<f32>(0.0, 1.0, 0.0);
        f.normal = f.up;
    } else {
        f.right = normalize(cross(g.forward.xyz, vec3<f32>(0.0, 1.0, 0.0)));
        f.up = cross(f.right, g.forward.xyz);
        f.normal = -g.forward.xyz;
    }
    // The wind bends the top; the blade shortens a little as it leans. On
    // the ground field the bend comes from it (gusts, ripples, trampling).
    // (Only one of the two is worked out: the wind is the dear one.)
    var push: vec3<f32>;
    let fuv = field_uv(pos);
    if (st.f.w > 0.5 && fuv.x >= 0.0) {
        let b = textureSampleLevel(field_state, field_samp, fuv, 0.0).xy;
        push = vec3<f32>(b.x, 0.0, b.y) + flutter_at(phase);
    } else {
        push = wind_at(pos, phase);
    }
    let bend = push * st.b.y * size;
    let lean = min(length(bend) / size, 0.9);
    f.top = pos + f.up * size * sqrt(1.0 - lean * lean) + bend;
    return f;
}

// Lighting pass: one light evaluation per sprite (at its middle), instead
// of one per vertex. Sprites are one color plus their gradient.
@compute @workgroup_size(64)
fn cs_sprite_light(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= u32(st.f.y)) {
        return;
    }
    let w = (u32(st.f.x) + id.x) * SPRITE_WORDS;
    let pos = vec3<f32>(bitcast<f32>(sprite_in[w]), bitcast<f32>(sprite_in[w + 1u]), bitcast<f32>(sprite_in[w + 2u]));
    let size = bitcast<f32>(sprite_in[w + 3u]);
    let color = vec3<f32>(bitcast<f32>(sprite_in[w + 4u]), bitcast<f32>(sprite_in[w + 5u]), bitcast<f32>(sprite_in[w + 6u]));
    let phase = bitcast<f32>(sprite_in[w + 7u]);
    let out = u32(st.f.z) + id.x;
    let tint = color * st.d.rgb;
    if (st.b.w > 0.5) {
        sprite_lit[out] = vec4<f32>(tint + st.c.rgb, 1.0);
        return;
    }
    if (sprite_dropped(pos)) {
        return;
    }
    let f = sprite_frame(pos, size, phase);
    var m: Mat;
    m.color = vec4<f32>(1.0, 1.0, 1.0, 0.0);
    m.emissive = vec4<f32>(st.c.rgb, 1.0);
    // On the ground field the point light comes from its grass light map.
    m.extra = vec4<f32>(0.0, 0.0, select(0.0, 2.0, st.f.w > 0.5), 0.0);
    // Glyph sprites are thin: light wraps around them.
    sprite_lit[out] = vec4<f32>(shade(mix(pos, f.top, 0.5), f.normal, tint, m, 1.0), 1.0);
}

@vertex
fn vs_sprite(@builtin(vertex_index) vi: u32, s: SpriteIn) -> SpriteOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, 0.0), vec2<f32>(0.5, 0.0), vec2<f32>(-0.5, 1.0),
        vec2<f32>(-0.5, 1.0), vec2<f32>(0.5, 0.0), vec2<f32>(0.5, 1.0),
    );
    let c = corners[vi];
    var o: SpriteOut;
    // Dropped sprites collapse off screen.
    if (sprite_dropped(s.pos)) {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let f = sprite_frame(s.pos, s.size, s.phase);
    let top = f.top;
    let w = s.size * st.a.z * sprite_widen(s.pos);
    let p = s.pos + f.right * (c.x * w) + (top - s.pos) * c.y;

    // Pick the glyph by how the blade leans on screen: \ | / …
    var layer = st.a.x + f32(s.glyph % max(u32(st.a.y), 1u));
    let steps = st.a.w;
    if (steps > 1.5) {
        let cb = g.view_proj * vec4<f32>(s.pos, 1.0);
        let ct = g.view_proj * vec4<f32>(top, 1.0);
        let d = ct.xy / ct.w - cb.xy / cb.w;
        let slant = d.x * g.params.z / max(abs(d.y), 1e-4);
        let k = clamp(slant * st.d.w * 0.5 + 0.5, 0.0, 1.0);
        let variants = max(floor(st.a.y / steps), 1.0);
        let v = f32(s.glyph % u32(variants));
        layer = st.a.x + v * steps + round(k * (steps - 1.0));
    }
    o.clip = g.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.uv = vec2<f32>(c.x + 0.5, 1.0 - c.y);
    var lit = s.lit.rgb;
    if (g.fog2.y > 0.5 && (u32(st.e.w) & 2u) == 0u) {
        let d = length(p - g.eye.xyz);
        let fog = 1.0 - exp(-max(d - g.fog2.x, 0.0) * max(g.fog.w, 0.0));
        lit = mix(lit, g.fog.rgb, fog);
    }
    o.color = lit;
    o.layer = i32(layer);
    o.normal = f.normal;
    return o;
}

@fragment
fn fs_sprite(i: SpriteOut) -> FsOut {
    var cov = textureSample(glyph_tex, glyph_samp, i.uv, i.layer).r;
    // Keep thin strokes from vanishing as the glyph shrinks: lift the
    // coverage with the mip level before the cutout.
    let dims = vec2<f32>(textureDimensions(glyph_tex));
    let dx = dpdx(i.uv) * dims;
    let dy = dpdy(i.uv) * dims;
    let lod = 0.5 * log2(max(max(dot(dx, dx), dot(dy, dy)), 1e-8));
    cov = cov * (1.0 + max(lod, 0.0) * 0.35);
    if (cov < st.b.z) {
        discard;
    }
    // uv.y = 1 at the root, 0 at the tip.
    let color = i.color * mix(1.0, st.e.x, i.uv.y);
    var o: FsOut;
    o.color = vec4<f32>(color, max(dot(i.world - g.eye.xyz, g.forward.xyz), 1e-4));
    o.normal = vec4<f32>(i.normal, st.c.w);
    return o;
}
