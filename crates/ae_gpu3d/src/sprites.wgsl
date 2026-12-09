// Glyph sprites: one glyph per instanced quad standing in the world
// (grass blades, flowers, fireflies, embers). Appended to scene.wgsl, so
// it shares the globals, lights, shading, shadows, fog and glyph array.

struct SpriteStyle {
    a: vec4<f32>,   // x = first layer, y = count, z = glyph width / height, w = lean steps (0/1 = none)
    b: vec4<f32>,   // x = facing (0 upright, 1 camera), y = wind amount, z = alpha cutoff, w = unlit
    c: vec4<f32>,   // rgb = emissive, w = style id (normal alpha, for the ASCII pass)
    d: vec4<f32>,   // rgb = tint, w = lean sensitivity
    e: vec4<f32>,   // x = root brightness (gradient; 1 = flat), y/z = fade near/far, w = fade on
};

@group(1) @binding(2) var<uniform> st: SpriteStyle;

struct SpriteIn {
    @location(0) pos: vec3<f32>,
    @location(1) size: f32,
    @location(2) color: vec3<f32>,
    @location(3) phase: f32,
    @location(4) glyph: u32,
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
    let dir = g.wind.xy;
    let strength = g.wind.z;
    let t = g.wind2.y;
    let gust = value_noise(p.xz * g.wind.w - dir * t * g.wind2.x);
    let flutter = sin(t * 2.7 + phase * 6.2831853) * g.wind2.z;
    let push = strength * (0.25 + 0.75 * gust + flutter);
    return vec3<f32>(dir.x, 0.0, dir.y) * push;
}

@vertex
fn vs_sprite(@builtin(vertex_index) vi: u32, s: SpriteIn) -> SpriteOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, 0.0), vec2<f32>(0.5, 0.0), vec2<f32>(-0.5, 1.0),
        vec2<f32>(-0.5, 1.0), vec2<f32>(0.5, 0.0), vec2<f32>(0.5, 1.0),
    );
    let c = corners[vi];
    var o: SpriteOut;
    // Distance thinning: a stable per-sprite random number against the
    // share kept at this distance. Dropped sprites collapse off screen.
    if (st.e.w > 0.5) {
        let keep = clamp((st.e.z - distance(s.pos, g.eye.xyz)) / (st.e.z - st.e.y), 0.0, 1.0);
        if (hash2(s.pos.xz * 17.0 + vec2<f32>(3.1, 7.7)) >= keep) {
            o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return o;
        }
    }
    var right: vec3<f32>;
    var up: vec3<f32>;
    var normal: vec3<f32>;
    if (st.b.x < 0.5) {
        // Upright: turn around Y to face the camera; lit from above.
        let to_eye = g.eye.xyz - s.pos;
        var h = vec3<f32>(to_eye.x, 0.0, to_eye.z);
        if (dot(h, h) < 1e-8) {
            h = -vec3<f32>(g.forward.x, 0.0, g.forward.z + 1e-4);
        }
        right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), normalize(h)));
        up = vec3<f32>(0.0, 1.0, 0.0);
        normal = up;
    } else {
        right = normalize(cross(g.forward.xyz, vec3<f32>(0.0, 1.0, 0.0)));
        up = cross(right, g.forward.xyz);
        normal = -g.forward.xyz;
    }
    let h = s.size;
    let w = s.size * st.a.z;
    // The wind bends the top; the blade shortens a little as it leans.
    let bend = wind_at(s.pos, s.phase) * st.b.y * h;
    let lean = min(length(bend) / h, 0.9);
    let top = s.pos + up * h * sqrt(1.0 - lean * lean) + bend;
    let p = s.pos + right * (c.x * w) + (top - s.pos) * c.y;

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
    // Light once per vertex (a sprite is one color plus its gradient):
    // shadows and lights are sampled at the sprite's middle.
    let tint = s.color * st.d.rgb;
    var lit: vec3<f32>;
    if (st.b.w > 0.5) {
        lit = tint + st.c.rgb;
    } else {
        var m: Mat;
        m.color = vec4<f32>(1.0, 1.0, 1.0, 0.0);
        m.emissive = vec4<f32>(st.c.rgb, 1.0);
        // Glyph sprites are thin: light wraps around them.
        lit = shade(mix(s.pos, top, 0.5), normal, tint, m, 1.0);
    }
    if (g.fog2.y > 0.5) {
        let d = length(p - g.eye.xyz);
        let f = 1.0 - exp(-max(d - g.fog2.x, 0.0) * max(g.fog.w, 0.0));
        lit = mix(lit, g.fog.rgb, f);
    }
    o.color = lit;
    o.layer = i32(layer);
    o.normal = normal;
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
